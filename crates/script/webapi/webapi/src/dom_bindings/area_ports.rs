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
        paint_skia::path::PathLength(&path.commands)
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

    /// Document::implementation (`dom_objects`).
    fn Implementation(&self, document: HostObjectId) -> HostResult {
        self.DocumentImplementation(document)
    }

    /// DocumentOrShadowRoot::getSelection (`dom_objects`).
    fn Selection(&self) -> HostResult {
        self.DocumentSelection()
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
            NodeRequest::Write { text, newline } => {
                let mut write = self.write_document.borrow_mut();
                webapi_dom::document::DocumentWrite(
                    &self.document,
                    if newline { "writeln" } else { "write" },
                    &text,
                    write.as_deref_mut(),
                )
            }
        }
    }
}

impl webapi_canvas::bindings::CanvasRenderingContextFactories for DOMJavaScriptBindings {
    /// html_canvas_element.cc GetCanvasRenderingContext: the WebGL context
    /// factory modules/webgl registers is the webgl area's context table.
    fn GetContext(
        &self,
        canvas: HostObjectId,
        document: &dom::Document,
        index: usize,
        request: webapi_canvas::html_canvas_element::GetContextRequest<'_>,
    ) -> HostResult {
        self.webgl_contexts.GetContext(
            canvas,
            || document.CanvasElementState(index),
            request.context_id,
            request.context_type,
            request.attributes,
        )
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
