//! NodeList / HTMLCollection membership (Blink core/dom/live_node_list.cc,
//! html_collection.cc, child_node_list.cc, static_node_list.h), moved from
//! `NodeCollection` and `DOMJavaScriptBindings::collection_nodes` in
//! crates/script/webapi/webapi/src/dom_bindings.rs. The facade keeps collection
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
    pub key: (dom::Node, u64),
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

/// The query of a TagCollectionNS (container_node.cc:1788-1793): the
/// namespace ("" for the null namespace, "*" for any) and the local name,
/// joined by NUL, which neither contains as a collection key.
pub fn TagNameNSQuery(namespace: &str, local_name: &str) -> String {
    format!("{namespace}\u{0}{local_name}")
}

/// TagCollectionNS::ElementMatches (tag_collection.cc:55-63): the local
/// name (or "*") and the namespace URI (or "*") match exactly.
fn TagNameNSMatches(node: &DOMNode, query: &str) -> bool {
    let (namespace, local_name) = query.split_once('\u{0}').unwrap_or(("", query));
    if local_name != "*" && local_name != node.Name() {
        return false;
    }
    let element_namespace = match node.Namespace() {
        DOMNamespace::kHTML => "http://www.w3.org/1999/xhtml",
        DOMNamespace::kSVG => "http://www.w3.org/2000/svg",
        DOMNamespace::kMathML => "http://www.w3.org/1998/Math/MathML",
        DOMNamespace::kNone => "",
    };
    namespace == "*" || namespace == element_namespace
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
            | "all"
            | "getElementsByTagName"
            | "getElementsByTagNameNS"
            | "getElementsByClassName"
            | "options"
            | "documentNamedItems"
            | "tableBodies"
            | "tableRows"
            | "sectionRows"
            | "rowCells"
            | "radioNodeList"
            | "radioImgNodeList"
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
        return CollectionNodes::Shared(document.EnumerableFormControlNodeIds(root));
    }
    // cpp: html_data_list_element.cc:58-61. The DOM owner retains the
    // tree-ordered options by membership revision.
    if collection.kind == "dataListOptions" {
        return CollectionNodes::Shared(document.DataListOptionNodeIds(root));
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
                "children" | "all" => element,
                "documentNamedItems" => document.DocumentNameMatches(child, &collection.query),
                // DocumentAllNameCollection::ElementMatches
                // (document_all_name_collection.cc:18-43).
                "documentAllNamedItems" => {
                    element && (node.FindAttribute("id").is_some_and(|id| id.value == collection.query)
                        || (node.Namespace() == DOMNamespace::kHTML
                            && matches!(node.Name(), "a" | "button" | "embed" | "form" | "frame"
                                | "frameset" | "iframe" | "img" | "input" | "map" | "meta"
                                | "object" | "select" | "textarea")
                            && node.FindAttribute("name").is_some_and(|name| name.value == collection.query)))
                }
                "getElementsByTagName" => {
                    element
                        && (collection.query == "*"
                            || node.Name() == collection.query
                            || (node.Namespace() == DOMNamespace::kHTML
                                && node.Name() == collection.query.to_ascii_lowercase()))
                }
                "getElementsByTagNameNS" => element && TagNameNSMatches(node, &collection.query),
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
                // Document::WindowNamedItems: window_name_collection.cc
                // WindowNameCollection::ElementMatches (an img, form, embed
                // or object by name, any element by id).
                "windowNamedItems" => {
                    element
                        && ((node.Namespace() == DOMNamespace::kHTML
                            && matches!(node.Name(), "img" | "form" | "embed" | "object")
                            && node
                                .FindAttribute("name")
                                .is_some_and(|name| name.value == collection.query))
                            || node
                                .FindAttribute("id")
                                .is_some_and(|id| id.value == collection.query))
                }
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
    if matches!(collection.kind.as_str(), "radioNodeList" | "radioImgNodeList") {
        result = document.RadioNodeListMembers(root, &collection.query, collection.kind == "radioImgNodeList");
    } else if collection.kind == "tableBodies" {
        result.extend(document.TableBodies(root).map(|i| document.Node(i).Id()));
    } else if collection.kind == "tableRows" {
        result.extend(document.TableRows(root).map(|i| document.Node(i).Id()));
    } else if collection.kind == "sectionRows" {
        result.extend(document.TableSectionRows(root).map(|i| document.Node(i).Id()));
    } else if collection.kind == "rowCells" {
        result.extend(document.TableRowCells(root).iter().map(|&i| document.Node(i).Id()));
    } else if collection.kind == "options" {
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
