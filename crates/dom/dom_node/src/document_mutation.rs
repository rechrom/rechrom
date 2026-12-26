//! The single typed DOM-mutation entry over the shared document arena and the
//! cross-engine effect values it produces.
//!
//! These are the `DocumentEngine` cores, hosted by DOM so script bindings can
//! apply a `DOMMutation` without depending on the assembly-tier `document`
//! crate. HTML fragment parsing (innerHTML) is supplied by the caller, as
//! `tree_mutation::ApplyMutation` already takes it: `html` depends on `dom`.

use crate::{
    dom_mutation::{
        DOMMutation, DOMMutationError, DOMMutationType, DOMNodeInsertion, DOMNodeOrString,
    },
    error::{DOMException, DOMExceptionKind},
    node_removal_observer::MutationFocusTurn,
    persistent_document::{DOMNodeType, PersistentDocument},
    DOM,
};
use cssom::CSSStyleSheet;
use foundation::LifecycleInvalidation;
use std::{cell::RefCell, rc::Rc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConnectedSubtreeRequest {
    pub root_node_id: u64,
    pub prepare_scripts: bool,
    pub image_request: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResourceRequest {
    ResetImage {
        node_id: u64,
    },
    LoadDeferredImage {
        node_id: u64,
    },
    ImageReferrerPolicyChanged {
        node_id: u64,
        previous: Option<String>,
    },
    DiscoverConnectedSubtree(ConnectedSubtreeRequest),
}

/// Cross-engine work produced by one document mutation.
///
/// The detailed selector invalidation set and accumulated style impact remain
/// resident in the Document, matching Blink's Node/Document dirty bits, and
/// the Document has already scheduled its own lifecycle
/// (`ScheduleDocumentLifecycle`). `invalidation` is only the lifecycle
/// summary Page merges; `resource` is the resource discovery work Page
/// routes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentEffects {
    pub invalidation: LifecycleInvalidation,
    pub resource: Vec<ResourceRequest>,
}

/// The Document's own scheduling for an invalidation it recorded:
/// LayoutObject::SetNeedsLayout -> LocalFrameView::ScheduleRelayout
/// (lifecycle at most kStyleClean), then Node::SetNeedsStyleRecalc ->
/// Document::ScheduleLayoutTreeUpdate (lifecycle kVisualUpdatePending;
/// core/dom/document.cc, core/dom/document_lifecycle.h).
pub fn ScheduleDocumentLifecycle(
    document: &PersistentDocument,
    invalidation: LifecycleInvalidation,
) {
    if invalidation.layout {
        document.Lifecycle().ScheduleLayout();
    }
    if invalidation.style {
        document.Lifecycle().ScheduleVisualUpdate();
    }
}

/// The streaming parser temporarily owns the same arena while the DOM
/// facade holds an empty swap slot. Route that borrowed-arena case through
/// the same document boundary without re-borrowing the facade.
pub fn AppendStyleSheetTo(
    document: &mut PersistentDocument,
    sheet: CSSStyleSheet,
) -> DocumentEffects {
    document.AppendStyleSheet(sheet);
    // StyleEngine::SetNeedsActiveStyleUpdate (style_engine.cc): a connected
    // sheet can change the active sheets and the referenced @font-face/image
    // resources. Active-sheet diffing decides whether computed geometry
    // changed, so layout is not invalidated here.
    let invalidation = LifecycleInvalidation::STYLE_AND_RESOURCES;
    ScheduleDocumentLifecycle(document, invalidation);
    DocumentEffects {
        invalidation,
        resource: Vec::new(),
    }
}

/// The node a scroll event for `target_node_id`'s ScrollableArea fires at
/// (PaintLayerScrollableArea::EnqueueScrollEventIfNeeded ->
/// Document::EnqueueScrollEventForNode, core/dom/document.cc): the Document
/// for the viewport scroller, whose area the LayoutView owns, otherwise the
/// scroller itself. None for a node that is not in the document. The offset
/// itself lives only on Layout's PaintLayerScrollableArea
/// (paint_layer_scrollable_area.h `scroll_offset_`); the Document records
/// none.
pub fn ScrollEventTarget(owner: &Rc<RefCell<DOM>>, target_node_id: u64) -> Option<u64> {
    let owner = owner.borrow();
    let tree = owner.GetDocument();
    let target = tree.FindNodeById(target_node_id)?;
    Some(
        if tree.Node(target).IsHTMLElement("html") || tree.Node(target).IsHTMLElement("body") {
            tree.Node(tree.Root()).Id()
        } else {
            target_node_id
        },
    )
}

pub fn ApplyDOMMutation(
    owner: &Rc<RefCell<DOM>>,
    mutation: &DOMMutation,
    parse_fragment: impl FnOnce(
        &mut PersistentDocument,
        &DOMMutation,
    ) -> Result<(usize, usize), DOMMutationError>,
) -> Result<DocumentEffects, DOMMutationError> {
    ApplyDOMMutationInTurn(owner, mutation, parse_fragment, None)
}

/// `ApplyDOMMutation` for a caller that lends its script turn to the
/// mutation: a removal's synchronous focus step (blur, focusout) runs
/// with that turn's listeners (`crate::node_removal_observer::MutationFocusTurn`).
/// `parse_fragment` is the innerHTML fragment parser the caller lends
/// (`html_parser::markup_fragment::ParseInnerHTMLFragment` in production).
pub fn ApplyDOMMutationInTurn(
    owner: &Rc<RefCell<DOM>>,
    mutation: &DOMMutation,
    parse_fragment: impl FnOnce(
        &mut PersistentDocument,
        &DOMMutation,
    ) -> Result<(usize, usize), DOMMutationError>,
    turn: Option<&mut dyn MutationFocusTurn>,
) -> Result<DocumentEffects, DOMMutationError> {
    if mutation.mutation_type == DOMMutationType::kParseDocument {
        return Err(DOMException {
            kind: DOMExceptionKind::InvalidArgument,
            message: "parse document requires the document parser",
        });
    }
    // cpp: Node::setTextContent -> ContainerNode::RemoveChildren and
    // CharacterData::setData. An empty replacement of an empty container,
    // or identical character data, leaves the render tree untouched. Node
    // allocation likewise attaches nothing. Still execute normal DOM
    // validation/application before suppressing cross-engine work.
    let no_lifecycle_change = match mutation.mutation_type {
        DOMMutationType::kCreateDocument
        | DOMMutationType::kCreateDocumentType
        | DOMMutationType::kCreateXMLDocument
        // A DOMParser Document has no browsing context: its parse renders
        // nothing and loads nothing.
        | DOMMutationType::kParseFromString
        | DOMMutationType::kCreateElement
        | DOMMutationType::kCreateText
        | DOMMutationType::kCreateComment
        | DOMMutationType::kCreateFragment
        | DOMMutationType::kCloneNode
        | DOMMutationType::kImportNode
        | DOMMutationType::kNotifyInlineStyleUnchanged
        | DOMMutationType::kSetDialogReturnValue => true,
        DOMMutationType::kSetTextContent => {
            let owner = owner.borrow();
            let tree = owner.GetDocument();
            tree.FindNodeById(mutation.target_node_id)
                .is_some_and(|index| {
                    let node = tree.Node(index);
                    match node.Type() {
                        DOMNodeType::kElement | DOMNodeType::kDocumentFragment => {
                            mutation.value.is_empty() && node.Children().is_empty()
                        }
                        DOMNodeType::kText
                        | DOMNodeType::kComment
                        | DOMNodeType::kProcessingInstruction => node.Data() == mutation.value,
                        _ => false,
                    }
                })
        }
        _ => false,
    };
    // cpp: ContainerNode::ChildrenChanged / Node::SetNeedsStyleRecalc:
    // detached DOM mutations still run all DOM semantics, but cannot dirty
    // the active render tree. A move into a detached parent can remove a
    // currently attached child, so sample both ends before application.
    let affects_active_tree = {
        let owner = owner.borrow();
        let tree = owner.GetDocument();
        let connected = |id| {
            tree.FindNodeById(id)
                .is_some_and(|index| tree.IsConnectedToDocument(index))
        };
        connected(mutation.target_node_id)
            || (matches!(
                mutation.mutation_type,
                DOMMutationType::kAppendChild
                    | DOMMutationType::kInsertBefore
                    | DOMMutationType::kReplaceChild
                    // Document::adoptNode removes the node from its parent.
                    | DOMMutationType::kAdoptNode
            ) && connected(mutation.child_node_id))
            || (mutation.mutation_type == DOMMutationType::kInsertNodes
                && mutation.nodes.iter().any(|item| match item {
                    DOMNodeOrString::Node(id) => connected(*id),
                    DOMNodeOrString::String(_) => false,
                }))
    };
    // The inserted subtree roots of a ParentNode / ChildNode insertion: each
    // node argument, or a DocumentFragment argument's children (taken
    // before the insertion empties it). New Text nodes need no discovery.
    let inserted_roots: Vec<u64> = if mutation.mutation_type == DOMMutationType::kInsertNodes {
        let owner = owner.borrow();
        let tree = owner.GetDocument();
        mutation
            .nodes
            .iter()
            .filter_map(|item| match item {
                DOMNodeOrString::Node(id) => tree.FindNodeById(*id),
                DOMNodeOrString::String(_) => None,
            })
            .flat_map(|index| {
                if tree.Node(index).Type() == DOMNodeType::kDocumentFragment {
                    tree.Node(index)
                        .Children()
                        .iter()
                        .map(|&child| tree.Node(child).Id())
                        .collect::<Vec<_>>()
                } else {
                    vec![tree.Node(index).Id()]
                }
            })
            .collect()
    } else {
        Vec::new()
    };
    // Element::setOuterHTML inserts the parsed nodes into the parent.
    let outer_html_parent = (mutation.mutation_type == DOMMutationType::kSetOuterHTML)
        .then(|| {
            let owner = owner.borrow();
            let tree = owner.GetDocument();
            let index = tree.FindNodeById(mutation.target_node_id)?;
            Some(tree.Node(tree.Node(index).Parent()?).Id())
        })
        .flatten();
    // Element::InsertAdjacent inserts the parsed nodes into the parent
    // (beforebegin / afterend) or into the element itself.
    let adjacent_html_container = (mutation.mutation_type
        == DOMMutationType::kInsertAdjacentHTML)
        .then(|| {
            let owner = owner.borrow();
            let tree = owner.GetDocument();
            let index = tree.FindNodeById(mutation.target_node_id)?;
            match mutation.insertion {
                DOMNodeInsertion::Before | DOMNodeInsertion::After => {
                    Some(tree.Node(tree.Node(index).Parent()?).Id())
                }
                _ => Some(mutation.target_node_id),
            }
        })
        .flatten();
    let attribute_mutation = matches!(
        mutation.mutation_type,
        DOMMutationType::kSetAttribute | DOMMutationType::kRemoveAttribute
    );
    let geometry_before = owner.borrow().GetMeasurementGeometryRevision();
    let geometry_recorded_by_dom = matches!(
        mutation.mutation_type,
        DOMMutationType::kAppendChild
            | DOMMutationType::kInsertBefore
            | DOMMutationType::kRemoveChild
            | DOMMutationType::kAdoptNode
            | DOMMutationType::kSetTextContent
            | DOMMutationType::kSetInnerHTML
            | DOMMutationType::kSetOuterHTML
            | DOMMutationType::kInsertAdjacentHTML
            | DOMMutationType::kReplaceChild
            | DOMMutationType::kInsertNodes
            | DOMMutationType::kSetControlValue
    );
    let changed_image_request = ChangedImageRequest(owner, mutation);
    crate::tree_mutation::ApplyMutation(owner, mutation, parse_fragment, turn)?;
    if no_lifecycle_change {
        return Ok(DocumentEffects::default());
    }
    let geometry_changed = owner.borrow().GetMeasurementGeometryRevision() != geometry_before;
    let connected_subtree = match mutation.mutation_type {
        // InlineCSSStyleDeclaration::DidMutate -> Element::
        // InvalidateStyleAttribute (inline_css_style_declaration.cc:36-55,
        // element.cc:13195-13203) never reaches AttributeChanged, so no
        // element ParseAttribute hook (script, image or style sheet
        // preparation) observes a CSSOM declaration write.
        DOMMutationType::kSetAttribute if mutation.inline_style.is_some() => None,
        DOMMutationType::kSetOuterHTML => {
            outer_html_parent.map(|root_node_id| ConnectedSubtreeRequest {
                root_node_id,
                prepare_scripts: false,
                image_request: true,
            })
        }
        // Fragment-parsed scripts are marked already started (as for
        // outerHTML); their images and other resources are discovered.
        DOMMutationType::kInsertAdjacentHTML => {
            adjacent_html_container.map(|root_node_id| ConnectedSubtreeRequest {
                root_node_id,
                prepare_scripts: false,
                image_request: true,
            })
        }
        DOMMutationType::kAppendChild
        | DOMMutationType::kInsertBefore
        | DOMMutationType::kReplaceChild => {
            Some(ConnectedSubtreeRequest {
                root_node_id: mutation.child_node_id,
                prepare_scripts: true,
                image_request: true,
            })
        }
        DOMMutationType::kSetAttribute
        | DOMMutationType::kSetTextContent
        | DOMMutationType::kSetInnerHTML => Some(ConnectedSubtreeRequest {
            root_node_id: mutation.target_node_id,
            prepare_scripts: mutation.mutation_type != DOMMutationType::kSetInnerHTML,
            image_request: mutation.mutation_type != DOMMutationType::kSetAttribute
                || IsImageRequestAttribute(mutation),
        }),
        _ => None,
    };
    let mut resource = Vec::with_capacity(
        usize::from(changed_image_request.is_some()) + usize::from(connected_subtree.is_some()),
    );
    if let Some(request) = changed_image_request {
        resource.push(request);
    }
    if let Some(request) = connected_subtree {
        resource.push(ResourceRequest::DiscoverConnectedSubtree(request));
    }
    resource.extend(inserted_roots.into_iter().map(|root_node_id| {
        ResourceRequest::DiscoverConnectedSubtree(ConnectedSubtreeRequest {
            root_node_id,
            prepare_scripts: true,
            image_request: true,
        })
    }));
    // InlineCSSStyleDeclaration::DidMutate -> Element::
    // InvalidateStyleAttribute (inline_css_style_declaration.cc:36-55,
    // element.cc:13195-13203) only marks the element for a local style
    // recalc and reaches no ParseAttribute resource hook: it connects no
    // style sheet owner and changes no image request. The declaration's
    // images are requested by that element's own style resolution.
    let inline_style_only = mutation.mutation_type == DOMMutationType::kSetAttribute
        && mutation.inline_style.is_some();
    let invalidation = LifecycleInvalidation {
        // The Document has already recorded the precise dirty nodes. This
        // is a lifecycle admission signal, not a duplicate invalidation.
        style: affects_active_tree,
        // Attribute mutations retain geometry until computed-style diffing
        // proves layout changed. Tree/text geometry facts belong to DOM:
        // head/hidden edits retain geometry until the actual CSS diff,
        // while moves and rendered semantic owners already revoke it.
        // Control-value setters also own their native early-return-on-equal
        // check; do not turn that no-op into an unconditional layout flush.
        layout: affects_active_tree
            && !attribute_mutation
            && (!geometry_recorded_by_dom || geometry_changed),
        active_style_sheets: affects_active_tree
            && !inline_style_only
            && !IsControlStateMutation(mutation.mutation_type),
        image_sources: affects_active_tree
            && !inline_style_only
            && MayChangeImageSelection(owner, mutation),
        ..LifecycleInvalidation::NONE
    };
    if invalidation.image_sources {
        // Trace attribution: which mutations ask for the document's image
        // discovery (the resource pass's whole-document walk).
        browser_tracing::instant_with_text(
            "dom",
            "DOM.ImageDiscoveryRequested",
            crate::dom_mutation::DOMMutationTypeName(mutation.mutation_type),
            &[],
        );
    }
    ScheduleDocumentLifecycle(owner.borrow().GetDocument(), invalidation);
    Ok(DocumentEffects {
        invalidation,
        resource,
    })
}

fn ChangedImageRequest(
    owner: &Rc<RefCell<DOM>>,
    mutation: &DOMMutation,
) -> Option<ResourceRequest> {
    if !matches!(
        mutation.mutation_type,
        DOMMutationType::kSetAttribute | DOMMutationType::kRemoveAttribute
    ) || !mutation.namespace_uri.is_empty()
        || !matches!(
            mutation.name.to_ascii_lowercase().as_str(),
            "src" | "srcset" | "sizes" | "referrerpolicy" | "crossorigin" | "loading"
        )
    {
        return None;
    }
    let owner = owner.borrow();
    let tree = owner.GetDocument();
    if mutation.name.eq_ignore_ascii_case("loading") {
        let node = tree.FindNodeById(mutation.target_node_id)?;
        if tree.Node(node).IsHTMLElement("img")
            && (mutation.mutation_type == DOMMutationType::kRemoveAttribute
                || !mutation.value.eq_ignore_ascii_case("lazy"))
        {
            return Some(ResourceRequest::LoadDeferredImage {
                node_id: mutation.target_node_id,
            });
        }
        return None;
    }
    if mutation.name.eq_ignore_ascii_case("referrerpolicy") {
        let node = tree.FindNodeById(mutation.target_node_id)?;
        if !tree.Node(node).IsHTMLElement("img") {
            return None;
        }
        return Some(ResourceRequest::ImageReferrerPolicyChanged {
            node_id: mutation.target_node_id,
            previous: tree
                .Node(node)
                .FindAttribute("referrerpolicy")
                .map(|attribute| attribute.value.clone()),
        });
    }
    tree.FindNodeById(mutation.target_node_id)
        .filter(|&index| tree.Node(index).IsHTMLElement("img"))
        .filter(|&index| {
            // Source src/srcset/sizes always SelectSourceURL, including
            // equal src writes which retry a previously failed resource.
            if matches!(
                mutation.name.to_ascii_lowercase().as_str(),
                "src" | "srcset" | "sizes"
            ) {
                return true;
            }
            let old = tree
                .Node(index)
                .FindAttribute(&mutation.name)
                .map(|attribute| attribute.value.as_str());
            let next = (mutation.mutation_type != DOMMutationType::kRemoveAttribute)
                .then_some(mutation.value.as_str());
            if mutation.name.eq_ignore_ascii_case("crossorigin") {
                let state = |value: Option<&str>| {
                    value.map(|value| value.eq_ignore_ascii_case("use-credentials"))
                };
                return state(old) != state(next);
            }
            old != next
        })
        .map(|_| ResourceRequest::ResetImage {
            node_id: mutation.target_node_id,
        })
}

/// Whether `mutation` can reach an image-selection hook, and so needs the
/// document's image discovery. Blink's ImageLoader and source selection
/// react only to their own hooks: HTMLImageElement / HTMLSourceElement /
/// HTMLInputElement / SVG image ParseAttribute for their request
/// attributes, and InsertedInto / RemovedFrom for tree changes. A control
/// value, character data, a textContent replacement or an unrelated
/// attribute reaches none; CSS
/// images follow the element's own style resolution
/// (`StyleImageReferenceRevision`).
/// A form control's value or editing state (HTMLInputElement /
/// TextControlElement setters): it restyles the control (:user-invalid,
/// :placeholder-shown) but reaches no style sheet owner and no image hook.
fn IsControlStateMutation(mutation_type: DOMMutationType) -> bool {
    matches!(
        mutation_type,
        DOMMutationType::kSetControlValue
            | DOMMutationType::kSetNonDirtyControlValue
            | DOMMutationType::kSetControlUserEdited
            | DOMMutationType::kSetControlNeedsValidityCheck
            | DOMMutationType::kSetTextControlInnerEditorValue
            | DOMMutationType::kSyncTextControlValueFromInnerEditor
    )
}

fn MayChangeImageSelection(owner: &Rc<RefCell<DOM>>, mutation: &DOMMutation) -> bool {
    if IsControlStateMutation(mutation.mutation_type) {
        return false;
    }
    match mutation.mutation_type {
        // RemovedFrom: a removed image element keeps its request; nothing
        // needs selecting.
        DOMMutationType::kRemoveChild => false,
        // InsertedInto of a Text, Comment or ProcessingInstruction node
        // reaches no image hook.
        DOMMutationType::kAppendChild
        | DOMMutationType::kInsertBefore
        | DOMMutationType::kReplaceChild => {
            let owner = owner.borrow();
            let tree = owner.GetDocument();
            tree.FindNodeById(mutation.child_node_id).is_none_or(|child| {
                !matches!(
                    tree.Node(child).Type(),
                    DOMNodeType::kText | DOMNodeType::kComment | DOMNodeType::kProcessingInstruction
                )
            })
        }
        DOMMutationType::kReplaceCharacterData
        // Node::setTextContent leaves at most one Text node: it can remove
        // image elements but inserts none.
        | DOMMutationType::kSetTextContent => false,
        DOMMutationType::kSetAttribute | DOMMutationType::kRemoveAttribute => matches!(
            mutation.name.to_ascii_lowercase().as_str(),
            "src" | "srcset" | "sizes" | "media" | "type" | "href" | "referrerpolicy"
                | "crossorigin" | "loading" | "width" | "height" | "data" | "poster"
        ) || mutation.name.to_ascii_lowercase().ends_with(":href"),
        _ => true,
    }
}

fn IsImageRequestAttribute(mutation: &DOMMutation) -> bool {
    matches!(
        mutation.mutation_type,
        DOMMutationType::kSetAttribute | DOMMutationType::kRemoveAttribute
    ) && mutation.namespace_uri.is_empty()
        && matches!(
            mutation.name.to_ascii_lowercase().as_str(),
            "src" | "srcset" | "sizes" | "referrerpolicy" | "crossorigin" | "loading"
        )
}
