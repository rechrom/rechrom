//! LayoutSVGResourceContainer and the SVGResource client bookkeeping it owns.
//!
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/layout/svg/layout_svg_resource_container.{h,cc} and the
//! SVGResource client registry of core/svg/svg_resource.cc:38-56,112-123.
//! Blink keeps the client set on the DOM-side SVGResource of the TreeScope;
//! Rechrom keeps it on the resource LayoutObject that SVGResource::Target
//! resolves to, keyed by the client element's DOM node (SVGResourceClient
//! identity is its element), never by a stored borrow. All state is
//! sequence-confined (`Cell` / `RefCell`); a subclass runs `FindCycle`
//! (through `SVGResources::Get*`) before it `borrow_mut`s a cache, because
//! the cycle walk re-enters other resources' caches.
#![allow(non_snake_case)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ops::{Deref, DerefMut};

use foundation::{Traceable, Visitor};
use layout_base::internal::layout_object::{LayoutObject, LayoutObjectClass};
use layout_base::internal::layout_object_factory_set::DOMNode;
use layout_base::internal::svg_layout_info::{SVGLayoutInfo, SVGLayoutResult};

use crate::layout_svg_hidden_container::LayoutSVGHiddenContainer;

/// LayoutSVGResourceType (layout_svg_resource_container.h:35-43).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutSVGResourceType {
    kMaskerResourceType,
    kMarkerResourceType,
    kPatternResourceType,
    kLinearGradientResourceType,
    kRadialGradientResourceType,
    kFilterResourceType,
    kClipperResourceType,
}

/// SVGResource's normal element client and ImageResourceObserver client have
/// distinct identities. Multiple mask layers targeting the same resource share
/// its observer client (svg_resource.cc:87-109, style_mask_source_image.cc:90-94).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ResourceClientKind {
    Element,
    ImageObserver,
}

/// SVGResourceClient identity: the client element's node and which of its
/// clients (SVGElementResourceClient or the mask ImageResourceObserver
/// wrapper).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SVGResourceClientKey {
    pub node: DOMNode,
    pub kind: ResourceClientKind,
}

impl SVGResourceClientKey {
    /// SVGResources::GetClient(object): the element client of `object`'s
    /// node. None for anonymous objects.
    pub fn ForElement(object: &LayoutObject) -> Option<Self> {
        Some(Self {
            node: object.DOMNodeHandle()?,
            kind: ResourceClientKind::Element,
        })
    }
    /// StyleMaskSourceImage::GetSVGResourceClient(object): the observer
    /// client of `object`'s node.
    pub fn ForImageObserver(object: &LayoutObject) -> Option<Self> {
        Some(Self {
            node: object.DOMNodeHandle()?,
            kind: ResourceClientKind::ImageObserver,
        })
    }
}

/// LayoutSVGResourceContainer::InvalidationMode
/// (layout_svg_resource_container.h:150-161).
pub type InvalidationModeMask = u8;
pub const kLayoutInvalidation: InvalidationModeMask = 1 << 0;
pub const kBoundariesInvalidation: InvalidationModeMask = 1 << 1;
pub const kPaintInvalidation: InvalidationModeMask = 1 << 2;
pub const kPaintPropertiesInvalidation: InvalidationModeMask = 1 << 3;
pub const kClipCacheInvalidation: InvalidationModeMask = 1 << 4;
pub const kFilterCacheInvalidation: InvalidationModeMask = 1 << 5;
pub const kInvalidateAll: InvalidationModeMask = kLayoutInvalidation
    | kBoundariesInvalidation
    | kPaintInvalidation
    | kPaintPropertiesInvalidation
    | kClipCacheInvalidation
    | kFilterCacheInvalidation;

#[repr(C)]
pub struct LayoutSVGResourceContainer {
    hidden: LayoutSVGHiddenContainer,
    // SVGResource::ClientEntry's cycle state remains with the native resource
    // identity. Document resource revision invalidates these cached results.
    pub(crate) client_cycle_cache: RefCell<crate::svg_resources::ResourceCycleCache>,
    // SVGResource::clients_ (svg_resource.h): registration count per client.
    clients: RefCell<HashMap<SVGResourceClientKey, u32>>,
    // completed_invalidations_mask_ / is_invalidating_
    // (layout_svg_resource_container.h:190-197).
    completed_invalidations_mask: Cell<InvalidationModeMask>,
    is_invalidating: Cell<bool>,
}

impl LayoutSVGResourceContainer {
    pub(crate) fn new(element: Option<DOMNode>) -> Self {
        Self {
            hidden: LayoutSVGHiddenContainer::new(element),
            client_cycle_cache: Default::default(),
            clients: Default::default(),
            completed_invalidations_mask: Cell::new(0),
            is_invalidating: Cell::new(false),
        }
    }
    pub fn IsSVGResourceContainer(&self) -> bool {
        true
    }

    /// The most-derived class's ResourceType() override.
    pub fn ResourceType(&self) -> LayoutSVGResourceType {
        match self.RuntimeClass() {
            LayoutObjectClass::SvgResourceMasker => LayoutSVGResourceType::kMaskerResourceType,
            LayoutObjectClass::SvgResourceMarker => LayoutSVGResourceType::kMarkerResourceType,
            LayoutObjectClass::SvgResourcePattern => LayoutSVGResourceType::kPatternResourceType,
            LayoutObjectClass::SvgResourceLinearGradient => {
                LayoutSVGResourceType::kLinearGradientResourceType
            }
            LayoutObjectClass::SvgResourceRadialGradient => {
                LayoutSVGResourceType::kRadialGradientResourceType
            }
            LayoutObjectClass::SvgResourceFilter => LayoutSVGResourceType::kFilterResourceType,
            LayoutObjectClass::SvgResourceClipper => LayoutSVGResourceType::kClipperResourceType,
            other => panic!("{other:?} is not an SVG resource container"),
        }
    }

    /// layout_svg_resource_container.h:65-71.
    pub fn IsSVGPaintServer(&self) -> bool {
        self.RuntimeClass().IsSVGPaintServer()
    }

    // SVGResource client registry (core/svg/svg_resource.cc).

    /// SVGResource::AddClient (svg_resource.cc:38-44).
    pub fn AddClient(&self, client: SVGResourceClientKey) {
        *self.clients.borrow_mut().entry(client).or_insert(0) += 1;
        // entry.cached_cycle_check = kNeedCheck.
        self.client_cycle_cache.borrow_mut().ResetClient(client);
        self.ClearInvalidationMask();
    }

    /// SVGResource::RemoveClient (svg_resource.cc:46-56). A client resolved
    /// to another target since it registered is not in this set; that miss
    /// is tolerated (Blink's registry lives on the id, not the target).
    pub fn RemoveClient(&self, client: SVGResourceClientKey) {
        let removed = {
            let mut clients = self.clients.borrow_mut();
            let Some(count) = clients.get_mut(&client) else {
                return;
            };
            *count -= 1;
            if *count != 0 {
                return;
            }
            clients.remove(&client);
            true
        };
        if removed {
            self.client_cycle_cache.borrow_mut().ForgetClient(client);
            // The last instance of |client| was removed. Clear its entry in
            // the resource's cache.
            self.RemoveClientFromCache(client);
        }
    }

    pub fn HasClient(&self, client: SVGResourceClientKey) -> bool {
        self.clients.borrow().contains_key(&client)
    }

    /// The registered clients, copied out so invalidation can re-enter the
    /// registry (SVGResource::NotifyContentChanged copies clients_.Keys()).
    pub fn Clients(&self) -> Vec<SVGResourceClientKey> {
        self.clients.borrow().keys().copied().collect()
    }

    /// SVGResource::InvalidateCycleCache (svg_resource.cc:112-115).
    pub fn InvalidateCycleCache(&self) {
        self.client_cycle_cache.borrow_mut().ResetAll();
    }

    /// SVGResource::NotifyContentChanged (svg_resource.cc:117-123).
    pub fn NotifyContentChanged(&self) {
        self.InvalidateCycleCache();
        for client in self.Clients() {
            let Some(object) = self.ClientLayoutObject(client) else {
                continue;
            };
            crate::svg_resources::ResourceContentChanged(object, client.kind, self);
        }
    }

    /// The client's LayoutObject, read live from this resource's Document
    /// (`element_->GetLayoutObject()`). None when the node or its object is
    /// gone.
    fn ClientLayoutObject(&self, client: SVGResourceClientKey) -> Option<&mut LayoutObject> {
        let document = self.GetNode()?.GetDocument();
        let node = document.GetLiveNode(client.node)?;
        unsafe { layout_base::internal::layout_object::LayoutObjectFromNode(node).as_mut() }
    }

    /// `ResourceForContainer(*this)->Target() == GetElement()`
    /// (layout_svg_resource_container.cc:36-44,182-184): this element is the
    /// first with its id in its TreeScope.
    pub fn IsActiveResource(&self) -> bool {
        let Some(node) = self.GetNode() else {
            return false;
        };
        let Some(id) = node.FastGetAttribute("id").filter(|id| !id.is_empty()) else {
            return false;
        };
        node.SVGResourceTarget(node.SVGResourceScope(), id) == Some(node)
    }

    pub fn ClearInvalidationMask(&self) {
        self.completed_invalidations_mask.set(0);
    }

    /// layout_svg_resource_container.cc:73-92.
    pub fn UpdateSVGLayout(&mut self, info: &SVGLayoutInfo) -> SVGLayoutResult {
        debug_assert!(self.NeedsLayout());
        self.ClearInvalidationMask();
        let result = self.hidden.UpdateSVGLayout(info);
        // Another object may reference this resource (e.g. a <rect>
        // referencing a clip-path), ensure that these clients have
        // paint-invalidation issued if we re-layout due to a viewport
        // dependence.
        if info.viewport_changed && result.has_viewport_dependence {
            self.RemoveAllClientsFromCache();
        }
        result
    }

    /// layout_svg_resource_container.cc:174-187. Blink schedules the
    /// resource's invalidation on the Document
    /// (Document::ScheduleSVGResourceInvalidation); the registry lives here,
    /// so the clients are notified directly.
    pub fn InvalidateClientsIfActiveResource(&self) {
        if !self.IsActiveResource() {
            return;
        }
        self.NotifyContentChanged();
    }

    /// layout_svg_resource_container.cc:308-335.
    pub fn MarkAllClientsForInvalidation(&self, invalidation_mask: InvalidationModeMask) {
        if self.is_invalidating.get() {
            return;
        }
        if !self.IsActiveResource() {
            return;
        }
        // Remove modes for which invalidations have already been performed.
        // If no modes remain we are done.
        let invalidation_mask = invalidation_mask & !self.completed_invalidations_mask.get();
        if invalidation_mask == 0 {
            return;
        }
        self.completed_invalidations_mask
            .set(self.completed_invalidations_mask.get() | invalidation_mask);
        self.is_invalidating.set(true);
        // Invalidate clients registered via an SVGResource.
        self.NotifyContentChanged();
        self.is_invalidating.set(false);
    }

    /// layout_svg_resource_container.cc:337-342.
    pub fn InvalidateCache(&self) {
        if self.EverHadLayout() {
            self.RemoveAllClientsFromCache();
        }
    }

    /// The most-derived RemoveAllClientsFromCache() override.
    pub fn RemoveAllClientsFromCache(&self) {
        let object: &LayoutObject = self;
        match self.RuntimeClass() {
            LayoutObjectClass::SvgResourceClipper => {
                Downcast::<crate::layout_svg_resource_clipper::LayoutSVGResourceClipper>(object)
                    .RemoveAllClientsFromCache()
            }
            LayoutObjectClass::SvgResourceMasker => {
                Downcast::<crate::layout_svg_resource_masker::LayoutSVGResourceMasker>(object)
                    .RemoveAllClientsFromCache()
            }
            LayoutObjectClass::SvgResourceFilter => {
                Downcast::<crate::layout_svg_resource_filter::LayoutSVGResourceFilter>(object)
                    .RemoveAllClientsFromCache()
            }
            LayoutObjectClass::SvgResourceMarker => {
                Downcast::<crate::layout_svg_resource_marker::LayoutSVGResourceMarker>(object)
                    .RemoveAllClientsFromCache()
            }
            LayoutObjectClass::SvgResourcePattern => {
                Downcast::<crate::layout_svg_resource_pattern::LayoutSVGResourcePattern>(object)
                    .RemoveAllClientsFromCache()
            }
            LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient => {
                Downcast::<crate::layout_svg_resource_gradient::LayoutSVGResourceGradient>(object)
                    .RemoveAllClientsFromCache()
            }
            other => panic!("{other:?} is not an SVG resource container"),
        }
    }

    /// The most-derived RemoveClientFromCache() override; the base returns
    /// false (layout_svg_resource_container.h:56-60).
    pub fn RemoveClientFromCache(&self, client: SVGResourceClientKey) -> bool {
        let object: &LayoutObject = self;
        match self.RuntimeClass() {
            LayoutObjectClass::SvgResourceFilter => {
                Downcast::<crate::layout_svg_resource_filter::LayoutSVGResourceFilter>(object)
                    .RemoveClientFromCache(client)
            }
            LayoutObjectClass::SvgResourcePattern => {
                Downcast::<crate::layout_svg_resource_pattern::LayoutSVGResourcePattern>(object)
                    .RemoveClientFromCache(client)
            }
            LayoutObjectClass::SvgResourceLinearGradient
            | LayoutObjectClass::SvgResourceRadialGradient => {
                Downcast::<crate::layout_svg_resource_gradient::LayoutSVGResourceGradient>(object)
                    .RemoveClientFromCache(client)
            }
            _ => false,
        }
    }

    /// layout_svg_resource_container.cc:196-208, after the hidden
    /// container's own StyleDidChange: a newly attached resource notifies
    /// the clients of its id.
    pub fn ResourceStyleDidChange(&self, old_style_is_null: bool) {
        if !old_style_is_null {
            return;
        }
        // The resource has been attached.
        self.InvalidateClientsIfActiveResource();
    }

    /// layout_svg_resource_container.cc:189-194, before the hidden
    /// container's own WillBeDestroyed.
    pub fn ResourceWillBeDestroyed(&self) {
        // The resource is being torn down.
        self.InvalidateClientsIfActiveResource();
    }
}

/// IsLayoutObjectOfResourceContainer (layout_svg_resource_container.cc:
/// 388-396).
fn IsLayoutObjectOfResourceContainer(object: &LayoutObject) -> bool {
    let mut current = object as *const LayoutObject;
    while let Some(object) = unsafe { current.as_ref() } {
        if object.IsSVGResourceContainer() {
            return true;
        }
        current = object.Parent();
    }
    false
}

/// LayoutSVGResourceContainer::StyleChanged
/// (layout_svg_resource_container.cc:398-405), called from
/// LayoutSVGModelObject::StyleDidChange (layout_svg_model_object.cc:179-199)
/// for an attached object whose style has a difference: the resource
/// containing `object` drops its cached content and invalidates its clients.
pub(crate) fn StyleChanged(
    object: &mut LayoutObject,
    diff: layout_style::style::style_difference::StyleDifference,
) {
    if object.Parent().is_null() || !diff.HasDifference() {
        return;
    }
    // If this LayoutObject is the child of a resource container and it
    // requires repainting because of changes to CSS properties such as
    // 'visibility', upgrade to invalidate layout.
    let needs_layout =
        diff.NeedsNormalPaintInvalidation() && IsLayoutObjectOfResourceContainer(object);
    crate::svg_resources::MarkForLayoutAndParentResourceInvalidation(object, needs_layout);
}

/// The resource classes are `#[repr(C)]` with their base first, as each
/// asserts; `object.RuntimeClass()` selected the class.
pub(crate) fn Downcast<T>(object: &LayoutObject) -> &T {
    unsafe { &*(object as *const LayoutObject).cast::<T>() }
}

impl Deref for LayoutSVGResourceContainer {
    type Target = LayoutSVGHiddenContainer;
    fn deref(&self) -> &Self::Target {
        &self.hidden
    }
}
impl DerefMut for LayoutSVGResourceContainer {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.hidden
    }
}
impl Traceable for LayoutSVGResourceContainer {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        self.hidden.Trace(visitor);
    }
}
impl foundation::DowncastFrom<LayoutObject> for LayoutSVGResourceContainer {
    fn AllowFrom(object: &LayoutObject) -> bool {
        object.IsSVGResourceContainer()
    }
}
const _: () = assert!(std::mem::offset_of!(LayoutSVGResourceContainer, hidden) == 0);
