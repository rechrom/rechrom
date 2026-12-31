//! The live collection, iterator and result-record tables of the host
//! protocol (cpp: webapi/dom_bindings.cc:990-1037): collection identity per
//! owner and key (NodeListsNodeData), static NodeLists, the members a
//! collection answers and the generated NodeList / HTMLCollection dispatch
//! over them (`webapi_dom::collection_binding`).
use super::*;

impl DOMJavaScriptBindings {
    pub(super) fn StoreCollection(&self, id: HostObjectId, collection: NodeCollection) {
        self.host_graph.Collection(id, &collection);
        self.collections.borrow_mut().insert(id, collection);
    }
    pub(super) fn StaticNodeList(&self, nodes: Vec<HostObjectId>) -> HostObjectRef {
        let id = self.allocate_collection_id();
        self.StoreCollection(
            id,
            NodeCollection {
                root: 0,
                kind: "snapshot".into(),
                query: String::new(),
                snapshot: nodes,
                membership_cache: RefCell::new(None),
            },
        );
        HostObjectRef { id }
    }
    pub(super) fn allocate_collection_id(&self) -> HostObjectId {
        let id = self.next_collection_id.get();
        self.next_collection_id.set(id + 1);
        id
    }
    /// A generated NodeList / HTMLCollection member over `members`, the
    /// collection's current members (`webapi_dom::collection_binding`).
    pub(super) fn DispatchCollection(
        &self,
        interface: &str,
        members: &[HostObjectId],
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let owner = self.document.borrow();
        webapi_dom::collection_binding::DispatchCollection(
            interface,
            owner.GetDocument(),
            members,
            operation,
            member,
            arguments,
        )
    }
    // HTMLAllCollection::item, AnonymousIndexedGetter and NamedGetter
    // (html_all_collection.cc:44-79). Only multiple matches need a cached
    // live collection. Do not retain arbitrary property misses.
    pub(super) fn DocumentAllItem(&self, root: HostObjectId, key: &str, indexed: bool) -> HostResult {
        let none = || Self::value(HostValue::Null(JavaScriptNull));
        if key.is_empty() {
            return none();
        }
        if indexed {
            if let Ok(index) = key.parse::<u32>() {
                if index != u32::MAX && index.to_string() == key {
                    let all = self.collection(root, "all", "");
                    let collections = self.collections.borrow();
                    let Some(collection) = collections.get(&all.id) else { return none() };
                    let nodes = self.collection_nodes(collection);
                    return nodes.get(index as usize).map_or_else(none, |&id| {
                        Self::value(HostValue::Object(HostObjectRef { id }))
                    });
                }
            }
        }
        let matches = NodeCollection {
            root,
            kind: "documentAllNamedItems".into(),
            query: key.into(),
            snapshot: Vec::new(),
            membership_cache: RefCell::new(None),
        };
        match &*self.collection_nodes(&matches) {
            [] => none(),
            &[id] => Self::value(HostValue::Object(HostObjectRef { id })),
            _ => Self::value(HostValue::Object(self.collection(root, &matches.kind, key))),
        }
    }

    // cpp: webapi/dom_bindings.cc:990-1006
    pub(super) fn collection(&self, root: HostObjectId, kind: &str, query: &str) -> HostObjectRef {
        if kind != "snapshot" {
            if let Some(id) = self
                .live_collection_ids
                .borrow()
                .get(&root)
                .and_then(|kinds| kinds.get(kind))
                .and_then(|queries| queries.get(query))
            {
                return HostObjectRef { id: *id };
            }
        }
        let mut collection = NodeCollection {
            root,
            kind: kind.into(),
            query: query.into(),
            snapshot: Vec::new(),
            membership_cache: RefCell::new(None),
        };
        if kind == "snapshot" {
            collection.kind = "query".into();
            collection.snapshot = self.collection_nodes(&collection).into_owned();
            collection.kind = "snapshot".into();
        }
        let id = self.allocate_collection_id();
        self.StoreCollection(id, collection);
        if kind != "snapshot" {
            self.live_collection_ids
                .borrow_mut()
                .entry(root)
                .or_insert_with(|| HashMap::new_in(self.binding_allocator.clone()))
                .entry(kind.to_owned())
                .or_insert_with(|| HashMap::new_in(self.binding_allocator.clone()))
                .insert(query.to_owned(), id);
        }
        HostObjectRef { id }
    }
    // cpp: webapi/dom_bindings.cc:1008-1037
    // Membership lives in the DOM area (`webapi_dom::collections`); only the
    // selector-query snapshot kind resolves here, through Style's selector
    // service.
    pub(super) fn collection_nodes<'a>(&self, collection: &'a NodeCollection) -> CollectionNodes<'a> {
        if collection.kind == "snapshot" {
            return CollectionNodes::Borrowed(&collection.snapshot);
        }
        let owner = self.document.borrow();
        let document = owner.GetDocument();
        if collection.kind == "query" {
            let Some(root) = document.FindNodeById(collection.root) else {
                return CollectionNodes::Owned(Vec::new());
            };
            let indices = self
                .selector_service
                .borrow_mut()
                .QueryAll(document, root, &collection.query)
                .expect("internal snapshot selector is validated before construction");
            return CollectionNodes::Owned(
                indices.into_iter().map(|i| document.Node(i).Id()).collect(),
            );
        }
        webapi_dom::collections::CollectionMembers(document, collection)
    }
}
