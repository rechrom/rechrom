//! The ports the facade implements for the areas' generated members that
//! reach outside their area (crates/script/webapi/README.md, store traits): the
//! DOM area's `NodeBindingHost` (the Page's focus door, the paint_skia
//! path value service and the CSS area's SelectorQuery, which the DOM area
//! may not name, the facade's live collection table and the Window store's
//! token lists, DOMImplementation and DOMSelection; its `NodeRequest`s
//! run here once the document borrow is released), the canvas area's
//! `CanvasRenderingContextFactories` (the webgl area's context table) and
//! the Page's pointer capture door a generated Element member defers to.
use super::*;

impl webapi_dom::bindings::NodeBindingHost for DOMJavaScriptBindings {
    fn IsPageVisible(&self) -> bool {
        self.services.host.read_page_visibility.as_ref().is_some_and(|read| read())
    }

    /// Document::hasFocus (core/dom/document.cc): the Page's
    /// FocusController state for the document's frame.
    fn DocumentHasFocus(&self, document: &dom::Document) -> bool {
        self.services
            .host
            .read_document_focus
            .as_ref()
            .and_then(|read| read(document.RootHandle()))
            .is_some_and(|focus| focus.has_focus)
    }

    /// SVGGeometryElement::getTotalLength (core/svg/svg_geometry_element.cc)
    /// -> Path::length() (platform/geometry/path.cc): the platform path
    /// value service lives in the paint_skia value root.
    fn PathLength(&self, path: &dom::svg_path_parser::ParsedSVGPath) -> Option<f32> {
        if !crate::modules::SVGDOM::AVAILABLE {
            return None;
        }
        paint_skia::path::PathLength(&path.commands)
    }

    /// SVGGeometryElement::getPointAtLength (svg_geometry_element.cc) ->
    /// Path::PointAtLength (platform/geometry/path.cc) over the same path
    /// value service.
    fn PathPointAtLength(
        &self,
        path: &dom::svg_path_parser::ParsedSVGPath,
        length: f32,
    ) -> Option<(f32, f32)> {
        if !crate::modules::SVGDOM::AVAILABLE {
            return None;
        }
        paint_skia::path::PathPointAtLength(&path.commands, length)
    }

    /// An SVG element's animated property object (`dom_objects`,
    /// `webapi_dom::svg_types`).
    fn SVGAnimatedProperty(
        &self,
        element: HostObjectId,
        attribute: &'static str,
        kind: webapi_dom::svg_types::SVGAnimatedPropertyKind,
    ) -> HostResult {
        if !crate::modules::SVGDOM::AVAILABLE {
            return Self::type_error("Illegal invocation");
        }
        self.DOMArea().SVGAnimatedProperty(element, attribute, kind)
    }

    /// SVGPointTearOff::CreateDetached in the Window's store.
    fn CreateSVGPoint(&self, x: f32, y: f32) -> HostResult {
        if !crate::modules::SVGDOM::AVAILABLE {
            return Self::type_error("Illegal invocation");
        }
        self.DOMArea().CreateSVGPoint(x, y)
    }

    /// SVGRectTearOff::CreateDetached in the Window's store.
    fn CreateSVGRect(&self) -> HostResult {
        if !crate::modules::SVGDOM::AVAILABLE {
            return Self::type_error("Illegal invocation");
        }
        self.DOMArea().CreateSVGRect()
    }

    /// ContainerNode::QuerySelectorAll (container_node.cc): SelectorQuery
    /// lives in the CSS area (Blink core/css); the static NodeList wrapper
    /// is the facade's collection table.
    fn QuerySelectorAll(
        &self,
        document: &dom::Document,
        index: usize,
        root: HostObjectId,
        selectors: HostValue,
    ) -> HostResult {
        let HostValue::String(selector) = selectors else {
            return Self::type_error("querySelectorAll requires a selector");
        };
        let snapshot = match webapi_css::selector_query::QueryAll(
            &self.selector_service,
            self.focused_node
                .and_then(|id| document.FindNodeById(id))
                .and_then(|index| document.ElementHandle(index)),
            document,
            index,
            &selector,
        ) {
            Ok(snapshot) => snapshot,
            Err(error) => return error,
        };
        let id = self.allocate_collection_id();
        let collection = NodeCollection {
            root,
            kind: "snapshot".into(),
            query: selector,
            snapshot,
            membership_cache: RefCell::new(None),
        };
        self.StoreCollection(id, collection);
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// ContainerNode::QuerySelector, Element::matches / closest over the CSS
    /// area's SelectorQuery.
    fn QuerySelector(
        &self,
        document: &dom::Document,
        index: usize,
        query: webapi_dom::node_binding::SelectorQueryOperation,
        selectors: HostValue,
    ) -> HostResult {
        use webapi_dom::node_binding::SelectorQueryOperation;
        let member = match query {
            SelectorQueryOperation::QuerySelector => "querySelector",
            SelectorQueryOperation::Matches => "matches",
            SelectorQueryOperation::Closest => "closest",
        };
        webapi_css::selector_query::QueryOne(
            &self.selector_service,
            self.focused_node
                .and_then(|id| document.FindNodeById(id))
                .and_then(|index| document.ElementHandle(index)),
            document,
            index,
            member,
            std::slice::from_ref(&selectors),
        )
    }

    /// ContainerNode::getElementsByTagName / getElementsByClassName and
    /// Document::getElementsByName: the root's cached live collection
    /// (NodeListsNodeData), kept in the facade's collection table.
    fn ElementsCollection(
        &self,
        root: HostObjectId,
        collection: webapi_dom::node_binding::ElementsCollectionKind,
        query: HostValue,
    ) -> HostResult {
        use webapi_dom::node_binding::ElementsCollectionKind;
        let kind = match collection {
            ElementsCollectionKind::TagName => "getElementsByTagName",
            ElementsCollectionKind::TagNameNS => "getElementsByTagNameNS",
            ElementsCollectionKind::ClassName => "getElementsByClassName",
            ElementsCollectionKind::Name => "getElementsByName",
        };
        let query = match (collection, query) {
            (_, HostValue::String(query)) => query,
            (ElementsCollectionKind::Name, HostValue::String16(units)) => {
                String::from_utf16_lossy(&units)
            }
            (ElementsCollectionKind::Name, _) => {
                return Self::type_error("getElementsByName requires a string")
            }
            _ => return Self::type_error(&format!("{kind} requires a string")),
        };
        Self::value(HostValue::Object(self.collection(root, kind, &query)))
    }

    /// Node::childNodes, ParentNode::children and the Document's
    /// HTMLCollection attributes: the root's one cached live collection
    /// (NodeListsNodeData), kept in the facade's collection table.
    fn LiveCollection(
        &self,
        root: HostObjectId,
        collection: webapi_dom::node_binding::LiveCollectionKind,
    ) -> HostResult {
        use webapi_dom::node_binding::LiveCollectionKind;
        let kind = match collection {
            LiveCollectionKind::ChildNodes => "childNodes",
            LiveCollectionKind::Children => "children",
            LiveCollectionKind::All => "all",
            LiveCollectionKind::Images => "images",
            LiveCollectionKind::Embeds => "embeds",
            LiveCollectionKind::Links => "links",
            LiveCollectionKind::Forms => "forms",
            LiveCollectionKind::Scripts => "scripts",
            LiveCollectionKind::Anchors => "anchors",
        };
        Self::value(HostValue::Object(self.collection(root, kind, "")))
    }

    /// DocumentOrShadowRoot::activeElement: the Page's FocusController
    /// state for the document's frame, else the focus the Window recorded.
    fn ActiveElement(&self, document: &dom::Document) -> Option<HostObjectId> {
        if let Some(read) = &self.services.host.read_document_focus {
            read(document.RootHandle()).and_then(|focus| focus.active_element)
        } else {
            self.focused_node
        }
    }

    /// Document::currentScriptForBinding: the script element the Window's
    /// script runner set (`SetCurrentScript`).
    fn CurrentScript(&self) -> Option<HostObjectId> {
        (self.current_script != 0).then_some(self.current_script)
    }

    /// Element::classList: the element's DOMTokenList over `class`
    /// (`token_lists`).
    fn ClassList(&self, element: HostObjectId) -> HostResult {
        self.TokenListFor(element, "class")
    }

    /// Element::part: the element's DOMTokenList over `part`
    /// (`token_lists`; element.cc:12845-12853).
    fn Part(&self, element: HostObjectId) -> HostResult {
        self.TokenListFor(element, "part")
    }

    /// Document::implementation (`dom_objects`).
    fn Implementation(&self, document: HostObjectId) -> HostResult {
        self.DocumentImplementation(document)
    }

    /// DocumentOrShadowRoot::getSelection (`dom_objects`).
    fn Selection(&self) -> HostResult {
        self.DocumentSelection()
    }

    /// Element's Attr node members over this realm's Attr nodes
    /// (`dom_objects`, `webapi_dom::named_node_map::ElementAttrNode`).
    fn AttrNode(
        &self,
        document: &dom::Document,
        element: HostObjectId,
        operation: webapi_dom::named_node_map::ElementAttrOperation,
    ) -> webapi_bindings::idl::IDLResult<(
        Option<HostObjectRef>,
        Option<dom::dom_mutation::DOMMutation>,
    )> {
        self.DOMArea().ElementAttrNode(document, element, operation)
    }
}

impl DOMJavaScriptBindings {
    /// Finish a generated operation of a node receiver with the mutable
    /// host: Document::createEvent's EventFactory (the events area's, over
    /// this host's event table) and Element::getClientRects /
    /// getBoundingClientRect's geometry door (`geometry_wrappers`); every
    /// other operation as `RunGenerated`.
    pub(super) fn RunGeneratedCall(
        &mut self,
        receiver: HostObjectId,
        operation: GeneratedOperation,
    ) -> HostResult {
        use webapi_dom::bindings::NodeOperation;
        use webapi_dom::node_binding::NodeRequest;
        match operation {
            GeneratedOperation::Dom(NodeOperation::Deferred(NodeRequest::CreateEvent {
                event_type,
            })) => webapi_events::bindings::CreateEventForDocument(self, &event_type),
            GeneratedOperation::Dom(NodeOperation::Deferred(NodeRequest::ClientRects {
                bounding,
            })) => self
                .ElementGeometryCall(
                    receiver,
                    if bounding {
                        "getBoundingClientRect"
                    } else {
                        "getClientRects"
                    },
                )
                .unwrap_or_else(|| Self::type_error("Illegal invocation")),
            operation => self.RunGenerated(receiver, operation),
        }
    }

    /// A Document member's request (`webapi_dom::node_binding::
    /// NodeRequest`), run once the document borrow is released:
    /// Range::Create, TreeWalker / NodeIterator::Create in the Window's
    /// store, and Document::write through the Page's parser door.
    pub(super) fn RunNodeRequest(
        &self,
        document: HostObjectId,
        request: webapi_dom::node_binding::NodeRequest,
    ) -> HostResult {
        use webapi_dom::node_binding::NodeRequest;
        match request {
            NodeRequest::CreateRange => self.CreateRange(document),
            NodeRequest::CreateTraversal {
                tree_walker,
                root,
                what_to_show,
                filter,
            } => self.CreateTraversal(
                if tree_walker {
                    "createTreeWalker"
                } else {
                    "createNodeIterator"
                },
                &[
                    HostValue::Object(root),
                    HostValue::Number(f64::from(what_to_show)),
                    filter.map_or(HostValue::Null(JavaScriptNull), HostValue::JavaScriptFunction),
                ],
            ),
            // Operations only: run by `RunGeneratedCall`, which holds the
            // mutable host they need.
            NodeRequest::CreateEvent { .. } | NodeRequest::ClientRects { .. } => {
                Self::type_error("Illegal invocation")
            }
            // Document::setTitle: the title element's creation, insertion
            // and text, each through the Document's mutation path.
            NodeRequest::SetTitle { title } => webapi_dom::document::DocumentSetTitle(
                &self.document,
                document,
                &title,
                &mut |mutation: &DOMMutation| (self.emit_mutation.borrow_mut())(mutation),
            ),
            request @ (NodeRequest::Write { .. } | NodeRequest::Open | NodeRequest::Close) => {
                // `PrepareDocumentParserMember` captures the request to run
                // it after every host borrow is released; a call that was
                // not prepared runs it here.
                if self.capture_document_parser_request.get() {
                    *self.document_parser_request.borrow_mut() = Some(request);
                    return HostResult::default();
                }
                RunDocumentParserRequest(
                    &self.document,
                    &self.document_parser,
                    &self.emit_mutation,
                    &self.listeners,
                    document,
                    request,
                )
            }
        }
    }

    /// Document.open / close / write / writeln (document.cc:3773-4314) on
    /// the Document `document`: the generated member's argument
    /// conversion and overload selection run now; its request runs in the
    /// continuation, once every host and document borrow is released,
    /// because Document::open replaces the Document's children through the
    /// Page's mutation path (frames, focus and layout detach with them) and
    /// the script-created parser builds into the Document. Each step is
    /// applied before the next starts, as in Blink.
    pub(super) fn PrepareDocumentParserMember(
        &mut self,
        call: &HostCall<'_>,
        document: HostObjectId,
    ) -> HostContinuation {
        self.capture_document_parser_request.set(true);
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| self.Invoke(call)));
        self.capture_document_parser_request.set(false);
        let request = self.document_parser_request.borrow_mut().take();
        let result = result.unwrap_or_else(|error| std::panic::resume_unwind(error));
        let Some(request) = request else {
            // A conversion error, a native answer (open(url, name,
            // features)) or an unhandled call.
            return Box::new(move |_| result);
        };
        let (owner, parser, emit, listeners) = (
            self.document.clone(),
            self.document_parser.clone(),
            self.emit_mutation.clone(),
            self.listeners.clone(),
        );
        Box::new(move |_| {
            RunDocumentParserRequest(&owner, &parser, &emit, &listeners, document, request)
        })
    }
}

/// Run a Document.open / close / write / writeln request
/// (`webapi_dom::document`) on the Document `document`.
fn RunDocumentParserRequest(
    owner: &Rc<RefCell<DOM>>,
    parser: &webapi_dom::document::DocumentParserSlot,
    emitter: &Rc<RefCell<DOMMutationEmitter>>,
    listeners: &ListenerTargets,
    document: HostObjectId,
    request: webapi_dom::node_binding::NodeRequest,
) -> HostResult {
    use webapi_dom::node_binding::NodeRequest;
    let mut emit = |mutation: &DOMMutation| (emitter.borrow_mut())(mutation);
    let mut remove_listeners = || RemoveAllEventListenersRecursively(owner, listeners);
    match request {
        NodeRequest::Write { text, newline } => webapi_dom::document::DocumentWrite(
            owner,
            document,
            if newline { "writeln" } else { "write" },
            &text,
            parser,
            &mut emit,
            &mut remove_listeners,
        ),
        NodeRequest::Open => {
            let result = webapi_dom::document::DocumentOpen(
                owner,
                document,
                parser,
                &mut emit,
                &mut remove_listeners,
            );
            // Document::open(isolate, type, replace) returns this Document
            // (document.cc:4255).
            if result.exception.is_some() || matches!(result.value, HostValue::Record(_)) {
                result
            } else {
                webapi_bindings::host_result::object(document)
            }
        }
        NodeRequest::Close => webapi_dom::document::DocumentClose(owner, document, parser),
        _ => unreachable!("not a Document parser request"),
    }
}

/// Document::RemoveAllEventListenersRecursively (document.cc, called by
/// Document::open at document.cc:3995-4003): Node::RemoveAllEventListeners
/// on every shadow-including inclusive descendant of the Document, then on
/// its LocalDOMWindow. A node without a listener target has no listeners,
/// so the walk visits the retained targets of connected nodes.
fn RemoveAllEventListenersRecursively(owner: &Rc<RefCell<DOM>>, listeners: &ListenerTargets) {
    let targets: Vec<_> = {
        let owner = owner.borrow();
        let d = owner.GetDocument();
        let listeners = listeners.borrow();
        let mut nodes: Vec<_> = listeners
            .iter()
            .filter(|entry| {
                let id = *entry.0;
                id != 0 && d.FindNodeById(id).is_some_and(|index| d.IsConnectedToDocument(index))
            })
            .map(|(_, target)| target.clone())
            .collect();
        // The Window's listeners after the Document's (document.cc:4000-4002).
        nodes.extend(listeners.get(&0).cloned());
        nodes
    };
    for target in targets {
        target.RemoveAllEventListeners();
    }
}

impl webapi_canvas::bindings::CanvasRenderingContextFactories for DOMJavaScriptBindings {
    fn Encoder(&self) -> Option<Rc<dyn webapi_canvas::ImageEncoder>> {
        if !self.canvas_modules.encoding {
            return None;
        }
        self.features().images.as_ref()?.create_encoder()
    }

    fn DataURL(&self, bytes: &[u8], mime: &str) -> String {
        webapi_fetch::file_reader::ToDataURL(bytes, mime)
    }

    // html_canvas_element.cc:1423-1457, kCanvasBlobSerialization.
    fn PostBlob(&self, callback: JavaScriptFunction, export: webapi_canvas::bindings::CanvasExport) {
        let owner = Rc::downgrade(&self.native_store);
        self.window_store.PostWindowTask(Box::new(move |runtime| {
            use webapi_canvas::CanvasStore;
            let Some(store) = owner.upgrade() else { return };
            let blob = match export.Encode() {
                Some((mime, bytes)) => store.CreateBlob(bytes.into(), mime),
                None => HostValue::Null(javascript::javascript_runtime::JavaScriptNull),
            };
            let result = runtime.CallValue(&HostValue::JavaScriptFunction(callback), &HostValue::default(), &[blob]);
            if let Some(thrown) = result.thrown {
                runtime.ReportException(&thrown);
            } else if let Some(exception) = result.exception {
                let error = runtime.NewError(exception.kind, &exception.message);
                runtime.ReportException(&error);
            }
        }));
    }

    /// HTMLCanvasElement::GetCanvasRenderingContext: built-in factories
    /// first, then any additional contexts registered by the embedder.
    fn GetContext(
        &self,
        canvas: HostObjectId,
        document: &dom::Document,
        index: usize,
        request: webapi_canvas::html_canvas_element::GetContextRequest<'_>,
    ) -> HostResult {
        // The "2d" factory modules/canvas registers
        // (CanvasRenderingContext2D::Factory): the Page's, through the
        // `create_canvas_2d` door. The element and its returned wrappers
        // share the Document namespace, even when the Window is reused.
        if request.context_type == ::canvas::CanvasContextType::Canvas2D {
            if !crate::modules::Canvas2D::AVAILABLE || !self.canvas_modules.drawing {
                return webapi_bindings::host_result::value(
                    HostValue::Null(javascript::javascript_runtime::JavaScriptNull),
                );
            }
            let create = self.services.host.create_canvas_2d.clone();
            return webapi_canvas::canvas_rendering_context_2d::GetContext2D(
                &*self.native_store,
                document,
                index,
                canvas,
                request.attributes,
                create
                    .as_ref()
                    .map(|create| &**create as &dyn Fn(u64) -> Option<::canvas::canvas_2d::Canvas2DContextFactory>),
            );
        }
        // The "bitmaprenderer" factory modules/canvas registers
        // (ImageBitmapRenderingContext::Factory); its DidDraw is the
        // Page's canvas dirty handler.
        if crate::modules::ImageBitmap::AVAILABLE && self.canvas_modules.image_bitmap
            && request.context_type == ::canvas::CanvasContextType::BitmapRenderer
        {
            let did_draw = self.canvas_dirty.clone().map(|handler| {
                let node = document.Node(index).Id();
                std::rc::Rc::new(move || handler(node)) as std::rc::Rc<dyn Fn()>
            });
            return webapi_canvas::image_bitmap_rendering_context::GetContextBitmapRenderer(
                &*self.native_store,
                document,
                index,
                canvas,
                request.attributes,
                did_draw,
            );
        }
        self.canvas_contexts.iter().find_map(|c| c.get_context(
            canvas, &|| document.CanvasElementState(index), request.context_id,
            request.context_type, request.attributes,
        )).unwrap_or_else(|| webapi_bindings::host_result::value(
            HostValue::Null(javascript::javascript_runtime::JavaScriptNull)
        ))
    }

    /// HTMLCanvasElementModule::transferControlToOffscreen: the canvas
    /// element state becomes the OffscreenCanvas's placeholder (its DOM node
    /// id names it to the Page), the OffscreenCanvas a Window store object.
    /// The placeholder's frames pushed from a worker thread reach the
    /// canvas's DidDraw (the Page's canvas dirty handler) in a Window task
    /// (HTMLCanvasElement::SetOffscreenCanvasResource).
    fn TransferControlToOffscreen(
        &self,
        _canvas: HostObjectId,
        document: &dom::Document,
        index: usize,
    ) -> webapi_bindings::idl::IDLResult<javascript::javascript_runtime::HostObjectRef> {
        if !crate::modules::OffscreenCanvas::AVAILABLE || !self.canvas_modules.offscreen {
            return Err(webapi_bindings::idl::IDLException::NotImplemented);
        }
        let owner = document.CanvasElementState(index);
        let node = document.Node(index).Id();
        let offscreen = webapi_canvas::offscreen_canvas::TransferControlToOffscreen(
            &*self.native_store,
            &owner,
            node,
        )?;
        let placeholder = owner.borrow().OffscreenCanvasPlaceholder();
        if let (Some(placeholder), Some(handler)) = (placeholder, self.canvas_dirty.clone()) {
            let did_draw: Rc<dyn Fn()> = Rc::new(move || handler(node));
            for supplement in &*self.supplements {
                supplement.observe_placeholder(&placeholder, &did_draw);
            }
        }
        Ok(offscreen)
    }
}

impl DOMJavaScriptBindings {
    /// Element::setPointerCapture / releasePointerCapture /
    /// hasPointerCapture (core/dom/element.cc:10091-10131) on the frame's
    /// PointerEventManager (the Window's bound Interaction), run once the
    /// document borrow is released. Without a frame nothing is captured.
    pub(super) fn RunPointerCapture(
        &self,
        operation: PointerCaptureOperation,
        pointer_id: i32,
        element: HostObjectId,
    ) -> HostResult {
        let Some(frame) = self.native_store.FrameInteraction() else {
            return if operation == PointerCaptureOperation::Has {
                Self::value(HostValue::Boolean(false))
            } else {
                HostResult::default()
            };
        };
        let (engine, document) = (&frame.engine, &frame.document);
        let result = match operation {
            PointerCaptureOperation::Set => engine
                .SetPointerCapture(document, pointer_id, element)
                .map(|()| false),
            PointerCaptureOperation::Release => engine
                .ReleasePointerCapture(document, pointer_id, element)
                .map(|()| false),
            PointerCaptureOperation::Has => {
                Ok(engine.Query().HasPointerCapture(document, pointer_id, element))
            }
        };
        match result {
            Ok(value) => Self::value(HostValue::Boolean(value)),
            Err(error) => {
                let (name, message) = match error {
                    interaction::pointer::PointerCaptureError::NoActivePointer => (
                        "NotFoundError",
                        "No active pointer with the given id is found.",
                    ),
                    interaction::pointer::PointerCaptureError::InvalidState => {
                        ("InvalidStateError", "InvalidStateError")
                    }
                };
                webapi_bindings::dom_exception::DOMExceptionRecord(name, message)
            }
        }
    }
}
