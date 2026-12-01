//! NodeList / HTMLCollection membership (Blink core/dom/live_node_list.cc,
//! html_collection.cc, child_node_list.cc, static_node_list.h), moved from
//! `NodeCollection` and `DOMJavaScriptBindings::collection_nodes` in
//! crates/webapi/webapi/src/dom_bindings.rs. The facade keeps collection
//! wrapper identity (ids, live-collection table, host graph) and the
//! selector-query snapshot kind, which runs through Style's selector
//! service.

use std::cell::RefCell;
use std::rc::Rc;

use dom::persistent_document::{DOMNamespace, DOMNode, DOMNodeType};
use dom::Document;
use javascript::javascript_runtime::HostObjectId;

#[derive(Clone)]
pub struct NodeCollection {
    pub root: HostObjectId,
    pub kind: String,
    pub query: String,
    pub snapshot: Vec<HostObjectId>,
    pub membership_cache: RefCell<Option<CollectionMembershipCache>>,
}
#[derive(Clone)]
pub struct CollectionMembershipCache {
    pub key: (dom::persistent_document::DOMOwnerHandle, u64),
    pub ids: Rc<Vec<HostObjectId>>,
}
// Rc<Vec> keeps the original miss allocation without copying IDs into Rc<[Id]>.
// The caller owns this view; no RefCell cache guard escapes the traversal.
pub enum CollectionNodes<'a> {
    Borrowed(&'a [HostObjectId]),
    Shared(Rc<Vec<HostObjectId>>),
    Owned(Vec<HostObjectId>),
}
impl std::ops::Deref for CollectionNodes<'_> {
    type Target = [HostObjectId];
    fn deref(&self) -> &[HostObjectId] {
        match self {
            Self::Borrowed(ids) => ids,
            Self::Shared(ids) => ids.as_slice(),
            Self::Owned(ids) => ids.as_slice(),
        }
    }
}
impl CollectionNodes<'_> {
    pub fn into_owned(self) -> Vec<HostObjectId> {
        match self {
            Self::Borrowed(ids) => ids.to_vec(),
            Self::Shared(ids) => ids.as_ref().clone(),
            Self::Owned(ids) => ids,
        }
    }
}
pub struct CollectionIterator {
    pub collection: HostObjectId,
    pub index: usize,
    pub done: bool,
}

impl CollectionIterator {
    /// A collection iterator over `collection`, at its first member.
    pub fn new(collection: HostObjectId) -> Self {
        Self {
            collection,
            index: 0,
            done: false,
        }
    }

    /// %ArrayIteratorPrototype%.next over the collection's current
    /// `members` (ECMA-262 23.1.5.2.1: the index past the length finishes
    /// the iterator for good, so `done` is sticky even when the live
    /// collection grows again): the next member, or None once done.
    pub fn Next(&mut self, members: &[HostObjectId]) -> Option<HostObjectId> {
        self.done = self.done || self.index >= members.len();
        if self.done {
            return None;
        }
        let id = members[self.index];
        self.index += 1;
        Some(id)
    }
}

// cpp: webapi/dom_bindings.cc:199-213
pub fn HasClasses(node: &DOMNode, query: &str) -> bool {
    let Some(classes) = node.FindAttribute("class") else {
        return false;
    };
    let mut any = false;
    for word in query
        .split(|c: char| matches!(c, ' ' | '\t'..='\r'))
        .filter(|s| !s.is_empty())
    {
        any = true;
        if !classes
            .value
            .split_ascii_whitespace()
            .any(|candidate| candidate == word)
        {
            return false;
        }
    }
    any
}

/// The members of every collection kind except the selector-query snapshot
/// (`kind == "query"`), which the facade resolves through Style before
/// calling here. Cacheable kinds reuse the membership of the same DOM arena
/// revision.
// cpp: webapi/dom_bindings.cc:1008-1037
pub fn CollectionMembers<'a>(
    document: &Document,
    collection: &'a NodeCollection,
) -> CollectionNodes<'a> {
    if collection.kind == "snapshot" {
        return CollectionNodes::Borrowed(&collection.snapshot);
    }
    let cache_key = matches!(
        collection.kind.as_str(),
        "childNodes"
            | "children"
            | "getElementsByTagName"
            | "getElementsByClassName"
            | "options"
            | "labels"
    )
    .then(|| document.CollectionMembershipKey())
    .flatten();
    if let Some(key) = cache_key {
        if let Some(cache) = collection
            .membership_cache
            .borrow()
            .as_ref()
            .filter(|cache| cache.key == key)
        {
            return CollectionNodes::Shared(cache.ids.clone());
        }
    }
    let Some(root) = document.FindNodeById(collection.root) else {
        return CollectionNodes::Owned(Vec::new());
    };
    if collection.kind == "formControls" {
        return CollectionNodes::Shared(document.ListedFormControlNodeIds(root));
    }
    fn visit(
        document: &Document,
        index: usize,
        collection: &NodeCollection,
        result: &mut Vec<HostObjectId>,
    ) {
        for &child in document.Node(index).Children() {
            let node = document.Node(child);
            let element = node.Type() == DOMNodeType::kElement;
            let matched = match collection.kind.as_str() {
                "childNodes" => true,
                "children" => element,
                "getElementsByTagName" => {
                    element
                        && (collection.query == "*"
                            || node.Name() == collection.query
                            || (node.Namespace() == DOMNamespace::kHTML
                                && node.Name() == collection.query.to_ascii_lowercase()))
                }
                "getElementsByClassName" => element && HasClasses(node, &collection.query),
                // html_collection.cc IsMatchingHTMLElement: the Document
                // collections (kDocImages, kDocEmbeds, kDocForms,
                // kDocScripts, kDocLinks, kDocAnchors).
                "images" => node.IsHTMLElement("img"),
                "embeds" => node.IsHTMLElement("embed"),
                "forms" => node.IsHTMLElement("form"),
                "scripts" => node.IsHTMLElement("script"),
                "links" => {
                    (node.IsHTMLElement("a") || node.IsHTMLElement("area"))
                        && node.FindAttribute("href").is_some()
                }
                "anchors" => node.IsHTMLElement("a") && node.FindAttribute("name").is_some(),
                // name_node_list.cc NameNodeList::ElementMatches.
                "getElementsByName" => {
                    element
                        && node
                            .FindAttribute("name")
                            .is_some_and(|name| name.value == collection.query)
                }
                _ => false,
            };
            if matched {
                result.push(node.Id());
            }
            if collection.kind != "childNodes" && collection.kind != "children" {
                visit(document, child, collection, result);
            }
        }
    }
    let mut result = Vec::new();
    if collection.kind == "options" {
        result = document.SelectOptionNodeIds(root);
    } else if collection.kind == "labels" {
        result = document
            .ElementInternalsLabels(root)
            .into_iter()
            .map(|label| document.Node(label).Id())
            .collect();
    } else {
        visit(document, root, collection, &mut result);
    }
    if let Some(key) = cache_key {
        let ids = Rc::new(result);
        *collection.membership_cache.borrow_mut() = Some(CollectionMembershipCache {
            key,
            ids: ids.clone(),
        });
        CollectionNodes::Shared(ids)
    } else {
        // Overflow, unknown kinds and transient query snapshots keep fresh traversal.
        collection.membership_cache.borrow_mut().take();
        CollectionNodes::Owned(result)
    }
}
