//! SVGTreeScopeResources, LocalSVGResource client registration, the SVG
//! element incoming-reference sets and Document's pending SVG resource
//! invalidations.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! - core/svg/svg_tree_scope_resources.{h,cc} (ResourceForId 15-30,
//!   ExistingResourceForId 32-40): one LocalSVGResource per `(TreeScope, id)`.
//! - core/svg/svg_resource.{h,cc}: SVGResource::AddClient / RemoveClient
//!   (38-57), AddObserver / RemoveObserver (87-104),
//!   LocalSVGResource::TargetChanged (217-228). Clients register on the id's
//!   resource, not on the target LayoutObject, so a client that attaches
//!   before its resource exists is notified when the target appears.
//! - core/svg/svg_element.cc AddReferenceTo / RemoveAllOutgoingReferences /
//!   NotifyIncomingReferences (1040-1100): href chains, use and textPath
//!   targets.
//! - core/dom/document.cc:3274-3285 ScheduleSVGResourceInvalidation /
//!   InvalidatePendingSVGResources: the DOM records the resources whose
//!   LayoutObjects must invalidate; Layout runs them when the layout tree
//!   is updated (`DOMLayoutMutations::EmitLayoutMutations` emits one
//!   `LayoutTreeUpdate::SVGResourceInvalidation` per entry).
//!
//! The SVGElement attribute, child and style notifications Chromium sends
//! straight to the resource LayoutObject (SVGClipPathElement /
//! SVGMaskElement / SVGGradientElement / SVGPatternElement::
//! SvgAttributeChanged and ChildrenChanged -> InvalidateCache,
//! SVGStopElement::SvgAttributeChanged / DidRecalcStyle ->
//! InvalidateAncestorResources, SVGFilterElement::InvalidateFilterChain /
//! SVGFilterPrimitiveStandardAttributes::Invalidate / PrimitiveAttributeChanged,
//! LayoutSVGResourceContainer::MarkForLayoutAndParentResourceInvalidation for
//! descendants) are recorded here by `InvalidateSVGResourcesFor`, because
//! dom_node names no Layout package. Stops and filter primitives have no
//! LayoutObject; they route to their resource ancestor as Chromium's DOM
//! does.
//!
//! Registration is written by Layout through the shared Document borrow it
//! holds during the lifecycle (LayoutObject::StyleDidChange runs inside
//! Document's lifecycle), so the registry is a sequence-confined `RefCell`.
#![allow(non_snake_case)]

use std::cell::RefCell;
use std::rc::Rc;
use std::collections::{HashMap, HashSet};

use super::{DOMNamespace, DOMNodeType, PersistentDocument};

type ResourceScope = layout_style::style::reference_clip_path_operation::SvgClipResourceScope;

/// Which SVGResourceClient of an element: its SVGElementResourceClient (or
/// PaintLayerResourceInfo), or the ImageResourceObserverWrapper a mask layer
/// registers through SVGResource::AddObserver (svg_resource.cc:59-104).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SVGResourceClientKind {
    Element,
    ImageObserver,
}

/// SVGResourceClient identity: the client element's node and which of its
/// clients.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SVGResourceClient {
    pub node: crate::Node,
    pub kind: SVGResourceClientKind,
}

/// One entry of Document::svg_resources_needing_invalidation_ together with
/// the SVGElement notifications that reach a resource LayoutObject.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum SVGResourceInvalidation {
    /// SVG{ClipPath,Mask,Gradient,Pattern,Marker}Element::SvgAttributeChanged
    /// for the element's own attribute -> LayoutSVGResourceContainer::
    /// InvalidateCache (svg_clip_path_element.cc:42-52,
    /// svg_mask_element.cc:84-106, svg_gradient_element.cc:92-112,135-138,
    /// svg_pattern_element.cc:108-134,157-160).
    InvalidateCache { node_id: u64 },
    /// A descendant of the resource changed (ChildrenChanged, a content
    /// element's attribute, style or text, a stop's DidRecalcStyle):
    /// LayoutSVGResourceContainer::InvalidateAncestorChainResources ->
    /// RemoveAllClientsFromCache (layout_svg_resource_container.cc:357-386,
    /// svg_stop_element.cc:49-73).
    RemoveAllClientsFromCache { node_id: u64 },
    /// SVGFilterElement::InvalidateFilterChain / PrimitiveAttributeChanged
    /// (svg_filter_element.cc:84-121,
    /// svg_filter_primitive_standard_attributes.cc:94-114,184-201): the
    /// filter element, a primitive or a primitive's child changed.
    InvalidateFilterChain { node_id: u64 },
    /// LocalSVGResource::TargetChanged (svg_resource.cc:217-228): `id` in
    /// `scope` resolves to another element (or none). The old target's
    /// container drops its caches, then every client of the id is notified.
    TargetChanged {
        scope: ResourceScope,
        id: String,
        old_target: Option<u64>,
    },
}

#[derive(Default)]
struct LocalSVGResource {
    // target_ (svg_resource.h): the element the id resolved to at the last
    // TargetChanged.
    target: Option<u64>,
    // clients_ (svg_resource.h): registration count per client.
    clients: HashMap<SVGResourceClient, u32>,
    // The IdTargetObserver callbacks of SVGURIReference::ObserveTarget
    // (svg_uri_reference.cc): elements whose href reads this id
    // (SVGGradientElement / SVGPatternElement::BuildPendingResource).
    id_observers: HashSet<u64>,
}

/// The root Document owns registrations across its tree scopes and the
/// pending invalidation queue. A first invalidation can precede any client.
#[derive(Default)]
struct SVGTreeScopeResources {
    // SVGTreeScopeResources::resources_, keyed by TreeScope and id.
    resources: HashMap<(ResourceScope, String), LocalSVGResource>,
    // SVGElementRareData::IncomingReferences / OutgoingReferences by node id.
    incoming: HashMap<u64, HashSet<u64>>,
    outgoing: HashMap<u64, HashSet<u64>>,
    // The ids each element observes (SVGURIReference::UnobserveTarget).
    observed: HashMap<u64, HashSet<(ResourceScope, String)>>,
    // Document::svg_resources_needing_invalidation_, in schedule order.
    pending: Vec<SVGResourceInvalidation>,
    pending_set: HashSet<SVGResourceInvalidation>,
    // An id-bearing element was inserted, removed or changed its id: every
    // registered id re-resolves its target (IdTargetObserverRegistry).
    targets_dirty: bool,
}

impl crate::supplementable::Supplement<crate::document_metadata::DocumentMetadata>
    for RefCell<SVGTreeScopeResources>
{
}

/// The seven LayoutSVGResourceType owners (layout_svg_resource_container.h:
/// 35-43).
fn IsResourceElementName(name: &str) -> bool {
    matches!(
        name,
        "clipPath" | "mask" | "filter" | "marker" | "linearGradient" | "radialGradient" | "pattern"
    )
}

impl PersistentDocument {
    fn ExistingSVGTreeScopeResources(&self) -> Option<Rc<RefCell<SVGTreeScopeResources>>> {
        self.RootDocumentSupplements().Get()
    }

    fn EnsureSVGTreeScopeResources(&self) -> Rc<RefCell<SVGTreeScopeResources>> {
        self.RootDocumentSupplements().Ensure()
    }

    // SVGResource client registry, written by Layout's SVGResources.

    /// SVGTreeScopeResources::ResourceForId(id) -> SVGResource::AddClient
    /// (svg_tree_scope_resources.cc:15-30, svg_resource.cc:38-44).
    pub fn SVGResourceAddClient(&self, scope: ResourceScope, id: &str, client: SVGResourceClient) {
        if id.is_empty() || scope.document_id != self.ArenaId() {
            return;
        }
        let target = self.SVGResourceCurrentTarget(scope, id);
        let resources = self.EnsureSVGTreeScopeResources();
        let mut registry = resources.borrow_mut();
        let resource = registry
            .resources
            .entry((scope, id.to_owned()))
            .or_insert_with(|| LocalSVGResource {
                target,
                ..Default::default()
            });
        *resource.clients.entry(client).or_insert(0) += 1;
    }

    /// SVGResource::RemoveClient (svg_resource.cc:46-57). Returns whether
    /// the last instance of `client` was removed, when the caller clears the
    /// client's entry in the resource container's cache.
    pub fn SVGResourceRemoveClient(
        &self,
        scope: ResourceScope,
        id: &str,
        client: SVGResourceClient,
    ) -> bool {
        let Some(resources) = self.ExistingSVGTreeScopeResources() else {
            return false;
        };
        let mut registry = resources.borrow_mut();
        let key = (scope, id.to_owned());
        let Some(resource) = registry.resources.get_mut(&key) else {
            return false;
        };
        let Some(count) = resource.clients.get_mut(&client) else {
            return false;
        };
        *count -= 1;
        if *count != 0 {
            return false;
        }
        resource.clients.remove(&client);
        // SVGTreeScopeResources::ProcessCustomWeakness drops a resource
        // nothing references any more.
        if resource.clients.is_empty() && resource.id_observers.is_empty() {
            registry.resources.remove(&key);
        }
        true
    }

    /// The clients registered on `id` in `scope` (SVGResource::clients_,
    /// copied as NotifyContentChanged copies `clients_.Keys()`).
    pub fn SVGResourceClients(&self, scope: ResourceScope, id: &str) -> Vec<SVGResourceClient> {
        let Some(resources) = self.ExistingSVGTreeScopeResources() else {
            return Vec::new();
        };
        let registry = resources.borrow();
        registry
            .resources
            .get(&(scope, id.to_owned()))
            .map(|resource| resource.clients.keys().copied().collect())
            .unwrap_or_default()
    }

    /// SVGElement::AddReferenceTo (svg_element.cc:1059-1064): `source`
    /// reads `target` (an href chain, a use or textPath target, a paint
    /// server embedded in a pattern); a change at `target` notifies
    /// `source` (NotifyIncomingReferences).
    pub fn AddSVGReference(&self, source: u64, target: u64) {
        if source == target {
            return;
        }
        let resources = self.EnsureSVGTreeScopeResources();
        let mut registry = resources.borrow_mut();
        registry.outgoing.entry(source).or_default().insert(target);
        registry.incoming.entry(target).or_default().insert(source);
    }

    /// SVGURIReference::ObserveTarget for `observer`'s href `id` in `scope`
    /// (svg_uri_reference.cc): when the id's target changes, `observer`
    /// rebuilds (BuildPendingResource -> InvalidateGradient /
    /// InvalidatePattern).
    pub fn ObserveSVGResourceTarget(&self, observer: u64, scope: ResourceScope, id: &str) {
        if id.is_empty() || scope.document_id != self.ArenaId() {
            return;
        }
        let target = self.SVGResourceCurrentTarget(scope, id);
        let resources = self.EnsureSVGTreeScopeResources();
        let mut registry = resources.borrow_mut();
        registry
            .resources
            .entry((scope, id.to_owned()))
            .or_insert_with(|| LocalSVGResource {
                target,
                ..Default::default()
            })
            .id_observers
            .insert(observer);
        registry
            .observed
            .entry(observer)
            .or_default()
            .insert((scope, id.to_owned()));
    }

    /// SVGElement::RemoveAllOutgoingReferences + SVGURIReference::
    /// UnobserveTarget for `source` (ClearResourceReferences,
    /// svg_gradient_element.cc:87-90): before it collects again or when its
    /// resource LayoutObject is destroyed.
    pub fn ClearSVGReferences(&self, source: u64) {
        let Some(resources) = self.ExistingSVGTreeScopeResources() else {
            return;
        };
        let mut registry = resources.borrow_mut();
        if let Some(targets) = registry.outgoing.remove(&source) {
            for target in targets {
                if let Some(sources) = registry.incoming.get_mut(&target) {
                    sources.remove(&source);
                    if sources.is_empty() {
                        registry.incoming.remove(&target);
                    }
                }
            }
        }
        if let Some(observed) = registry.observed.remove(&source) {
            for key in observed {
                if let Some(resource) = registry.resources.get_mut(&key) {
                    resource.id_observers.remove(&source);
                    if resource.clients.is_empty() && resource.id_observers.is_empty() {
                        registry.resources.remove(&key);
                    }
                }
            }
        }
    }

    /// SVGElement::SetOfIncomingReferences (svg_element.cc:1053-1057): the
    /// elements reading `target`, by node id.
    pub fn SVGIncomingReferences(&self, target: u64) -> Vec<u64> {
        let Some(resources) = self.ExistingSVGTreeScopeResources() else {
            return Vec::new();
        };
        let registry = resources.borrow();
        registry
            .incoming
            .get(&target)
            .map(|sources| sources.iter().copied().collect())
            .unwrap_or_default()
    }

    /// `TreeScope::getElementById(id)` in `scope`, by node id.
    fn SVGResourceCurrentTarget(&self, scope: ResourceScope, id: &str) -> Option<u64> {
        if scope.document_id != self.ArenaId() {
            return None;
        }
        let root = self.FindNodeById(scope.tree_scope_id)?;
        self.FindElementByIdInTreeScope(root, id)
            .map(|index| self.arena[index].id)
    }

    // Pending invalidations (Document::ScheduleSVGResourceInvalidation).

    fn ScheduleSVGResourceInvalidation(&mut self, invalidation: SVGResourceInvalidation) {
        {
            let state = self.EnsureSVGTreeScopeResources();
            let mut resources = state.borrow_mut();
            if resources.pending_set.insert(invalidation.clone()) {
                resources.pending.push(invalidation);
            }
        }
        // The invalidation is delivered with the next layout-tree update;
        // make sure a lifecycle runs (Document::ScheduleLayoutTreeUpdate).
        self.paint_updates
            .impact
            .Merge(crate::style_state::StyleUpdateImpact {
                reattach: false,
                layout: false,
                paint: true,
            });
        self.lifecycle.ScheduleVisualUpdate();
    }

    /// An element's id changed, or an id-bearing subtree was inserted or
    /// removed: the IdTargetObserverRegistry notifies the observers of the
    /// affected ids. Every registered id is re-resolved when the pending
    /// invalidations are taken.
    pub(crate) fn SVGResourceTargetsMayHaveChanged(&mut self) {
        if foundation::WEB_MODULES.svg.is_none() {
            return;
        }
        let Some(state) = self.ExistingSVGTreeScopeResources() else {
            return;
        };
        {
            let mut registry = state.borrow_mut();
            if registry.resources.is_empty() {
                return;
            }
            registry.targets_dirty = true;
        }
        self.paint_updates
            .impact
            .Merge(crate::style_state::StyleUpdateImpact {
                reattach: false,
                layout: false,
                paint: true,
            });
        self.lifecycle.ScheduleVisualUpdate();
    }

    fn IsSVGResourceElement(&self, index: usize) -> bool {
        let node = self.Node(index);
        node.Type() == DOMNodeType::kElement
            && node.Namespace() == DOMNamespace::kSVG
            && IsResourceElementName(node.Name())
    }

    /// The SVGElement notifications of a change at `node` (an element's
    /// attribute when `own_attribute`, else its style, children or text):
    /// LayoutSVGResourceContainer::MarkForLayoutAndParentResourceInvalidation's
    /// InvalidateDependentElements + InvalidateAncestorChainResources
    /// (layout_svg_resource_container.cc:344-386) on the DOM side. Walking
    /// the flat-tree ancestors, each element's incoming references are
    /// notified, and the nearest resource element is scheduled. The
    /// traversal visits each element once (GetDependencyTraversalVisitedSet,
    /// svg_element.cc:1066-1074).
    pub(crate) fn InvalidateSVGResourcesFor(&mut self, node: usize, own_attribute: bool) {
        if foundation::WEB_MODULES.svg.is_none() {
            return;
        }
        // Only SVG content and the text inside it reaches a resource.
        let element = match self.Node(node).Type() {
            DOMNodeType::kElement => Some(node),
            DOMNodeType::kText => self.FlatTreeParentElement(node),
            _ => None,
        };
        if !element.is_some_and(|element| self.Node(element).Namespace() == DOMNamespace::kSVG)
            || !self.IsConnectedToDocument(node)
        {
            return;
        }
        let mut scheduled = Vec::new();
        let mut dependents = Vec::new();
        {
            let state = self.ExistingSVGTreeScopeResources();
            let registry = state.as_ref().map(|state| state.borrow());
            let mut visited = HashSet::new();
            let mut worklist = vec![(node, own_attribute)];
            while let Some((start, own)) = worklist.pop() {
                if !visited.insert(start) {
                    continue;
                }
                // NotifyIncomingReferences -> LayoutSVGResourceContainer::
                // MarkForLayoutAndParentResourceInvalidation(*layout_object)
                // (layout_svg_resource_container.cc:344-386): a dependent
                // that reads the changed element (a textPath's <path>, a
                // clip <use>'s target) needs layout itself. Resource
                // dependents (href chains, filters) only drop their caches,
                // scheduled below.
                if start != node && !self.IsSVGResourceElement(start) {
                    dependents.push(start);
                }
                let mut current = Some(start);
                while let Some(index) = current {
                    // InvalidateDependentElements(*current).
                    if let Some(sources) = registry.as_ref()
                        .and_then(|registry| registry.incoming.get(&self.arena[index].id))
                    {
                        for &source in sources {
                            if let Some(source) = self.FindNodeById(source) {
                                worklist.push((source, false));
                            }
                        }
                    }
                    if self.IsSVGResourceElement(index) {
                        let node_id = self.arena[index].id;
                        scheduled.push(if self.Node(index).Name() == "filter" {
                            SVGResourceInvalidation::InvalidateFilterChain { node_id }
                        } else if index == start && own {
                            SVGResourceInvalidation::InvalidateCache { node_id }
                        } else {
                            SVGResourceInvalidation::RemoveAllClientsFromCache { node_id }
                        });
                        // The container processes the rest of the ancestors.
                        break;
                    }
                    current = self.FlatTreeParentElement(index);
                }
            }
        }
        for invalidation in scheduled {
            self.ScheduleSVGResourceInvalidation(invalidation);
        }
        for dependent in dependents {
            // Element::AttributeChanged's layout notification for the
            // dependent's LayoutObject (LayoutObject::
            // SetNeedsLayoutAndFullPaintInvalidation through
            // LayoutObject::UpdateFromElement); a dependent without one
            // (GetLayoutObject() null) is skipped as Blink skips it.
            if !self.MayHaveRenderedSubtree(dependent) {
                continue;
            }
            let id = self.arena[dependent].id;
            self.layout_updates.geometry_input_nodes.insert(id);
            self.layout_updates.MarkLayoutTreeRoot(id);
            self.paint_updates
                .impact
                .Merge(crate::style_state::StyleUpdateImpact::LAYOUT);
            self.lifecycle.ScheduleVisualUpdate();
        }
    }

    /// Whether SVG resource invalidations wait for the layout tree.
    /// Inline across the DOM boundary so a build without SVG drops the
    /// entire invalidation walk, including its resource observer callbacks.
    #[inline]
    pub fn HasPendingSVGResourceInvalidations(&self) -> bool {
        foundation::WEB_MODULES.svg.is_some() && self.ExistingSVGTreeScopeResources().is_some_and(|state| {
            let resources = state.borrow();
            !resources.pending.is_empty() || resources.targets_dirty
        })
    }

    /// Document::InvalidatePendingSVGResources (document.cc:3279-3285): swap
    /// the pending set out; Layout runs each entry. Registered ids whose
    /// target changed become TargetChanged entries
    /// (LocalSVGResource::TargetChanged), and their id observers rebuild.
    pub fn TakePendingSVGResourceInvalidations(&mut self) -> Vec<SVGResourceInvalidation> {
        let Some(state) = self.ExistingSVGTreeScopeResources() else {
            return Vec::new();
        };
        // Release the registry before re-resolving targets and notifying
        // observers. Both can schedule more invalidations on this document.
        let dirty = std::mem::take(&mut state.borrow_mut().targets_dirty);
        if dirty {
            let keys = state
                .borrow()
                .resources
                .keys()
                .cloned()
                .collect::<Vec<_>>();
            let mut changed = Vec::new();
            for (scope, id) in keys {
                let target = self.SVGResourceCurrentTarget(scope, &id);
                let mut registry = state.borrow_mut();
                let Some(resource) = registry.resources.get_mut(&(scope, id.clone())) else {
                    continue;
                };
                if resource.target == target {
                    continue;
                }
                let old_target = std::mem::replace(&mut resource.target, target);
                let observers = resource.id_observers.iter().copied().collect::<Vec<_>>();
                changed.push((scope, id, old_target, observers));
            }
            for (scope, id, old_target, observers) in changed {
                for observer in observers {
                    if let Some(index) = self.FindNodeById(observer) {
                        self.InvalidateSVGResourcesFor(index, true);
                    }
                }
                self.ScheduleSVGResourceInvalidation(SVGResourceInvalidation::TargetChanged {
                    scope,
                    id,
                    old_target,
                });
            }
        }
        let mut resources = state.borrow_mut();
        resources.pending_set.clear();
        std::mem::take(&mut resources.pending)
    }
}
