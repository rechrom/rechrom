//! MouseEvent's source LayoutObject coordinate queries (mouse_event.cc:63-76,
//! 475-522). The handle roots the original object; it contains no geometry copy.
use crate::{
    internal::{
        layout_box_model_object::LayoutBoxModelObject, layout_object::LayoutObject,
        layout_object_builder::LayoutObjectTree,
    },
    layout_engine::{LayoutEngine, LayoutRead},
};
use foundation::{DynamicTo, Persistent};
/// DraggedNodeImageBuilder's geometry, computed by the original Layout
/// ancestry/coordinate owner. Paint reads its own FirstFragment offset/slots.
pub struct NativeDragResourceImageFacts {
    pub resource_id: Option<u64>,
    pub image_rendering: style_values::EImageRendering,
    pub respect_orientation: bool,
}
pub struct NativeDragNodeImageGeometry {
    pub layer_client_id: u64,
    pub bounding_box: gfx::RectF,
}
pub struct NativeMouseCoordinateLayout {
    object: Persistent<LayoutObject>,
}
impl NativeMouseCoordinateLayout {
    fn new(object: *mut LayoutObject) -> Option<Self> {
        (!object.is_null()).then(|| Self {
            object: Persistent::from_ptr(object),
        })
    }
    fn object(&self) -> &LayoutObject {
        unsafe { &*self.object.Get() }
    }
    /// HTMLMediaElement::UpdateLayoutObject, cc:2535-2538. The handle
    /// invokes the actual native virtual; no LayoutObject escapes this API.
    pub fn UpdateMediaFromElement(&self, engine: &LayoutEngine) {
        let _scope = engine.NativeScrollPassScope();
        let object = unsafe { &mut *self.object.Get() };
        assert!(object.IsMedia());
        object.UpdateFromElement();
    }
    /// TextTrackContainer::UpdateDefaultFontSize reads LayoutVideo's actual
    /// content box (cc:112-128); generated-content replacement is not a video.
    pub fn VideoContentBoxSize(&self, engine: &LayoutEngine) -> Option<foundation::PhysicalSize> {
        let _scope = engine.NativeScrollPassScope();
        if !self.object().IsVideo() {
            return None;
        }
        let box_ = DynamicTo::<crate::internal::layout_box::LayoutBox>(self.object.Get());
        (!box_.is_null()).then(|| unsafe { (&*box_).PhysicalContentBoxRect().size })
    }
    pub fn IsDetached(&self) -> bool {
        self.object().WasDestroyedForTreeUpdate()
    }

    /// The handle roots the object. Its coordinate transforms use the
    /// factories of the document serving this event.
    pub fn WithObject<R>(&self, pass: LayoutRead<'_>, query: impl FnOnce(&LayoutObject) -> R) -> R {
        pass.WithLayoutTables(|| query(self.object()))
    }

    pub fn NonPseudoNodeId(&self) -> Option<u64> {
        // LayoutObject::NonPseudoNode (layout_object.h:1726-1752): node_
        // unless this is a pseudo element's object.
        if self.object().IsPseudoElement() {
            return None;
        }
        self.object().DOMNodeHandle().map(dom_node::Node::Id)
    }
    pub fn UserDrag(&self) -> style_values::EUserDrag {
        self.object().StyleRef().UserDrag()
    }
    pub fn IsImage(&self) -> bool {
        self.object().IsImage()
    }
    /// LayoutImageResource's live resource edge and the same ComputedStyle.
    /// The resource owner applies ForceOrientationIfNecessary, not Page.
    pub fn DragImageComputedStyleOwner(
        &self,
    ) -> Option<foundation::Persistent<layout_style::style::computed_style::ComputedStyle>> {
        self.object().IsImage().then(|| {
            foundation::Persistent::from_ptr(
                (self.object().StyleRef()
                    as *const layout_style::style::computed_style::ComputedStyle)
                    .cast_mut(),
            )
        })
    }
    pub fn DragResourceImageFacts(&self) -> Option<NativeDragResourceImageFacts> {
        self.object()
            .IsImage()
            .then(|| NativeDragResourceImageFacts {
                resource_id: self
                    .object()
                    .AttachedStyleResources()
                    .and_then(|resources| resources.image_resource_id),
                image_rendering: self.object().StyleRef().ImageRendering(),
                respect_orientation: self.object().StyleRef().ImageOrientation()
                    == foundation::RespectImageOrientationEnum::kRespectImageOrientation,
            })
    }

    pub fn IsSVG(&self) -> bool {
        self.object().IsSVG()
    }
    pub fn IsSVGRoot(&self) -> bool {
        self.object().IsSVGRoot()
    }
    pub fn Parent(&self) -> Option<Self> {
        Self::new(self.object().Parent())
    }
    pub fn NodeId(&self) -> Option<u64> {
        self.object().DOMNodeHandle().map(dom_node::Node::Id)
    }
    pub fn BorderOffset(&self) -> Option<(f32, f32)> {
        let box_ = unsafe { DynamicTo::<LayoutBoxModelObject>(self.object.Get()).as_ref() }?;
        let outsets = box_.BorderOutsets();
        Some((outsets.left.ToFloat(), outsets.top.ToFloat()))
    }
}

impl LayoutObjectTree {
    pub fn MouseTarget(&self, id: u64) -> Option<NativeMouseCoordinateLayout> {
        NativeMouseCoordinateLayout::new(std::ptr::from_ref(self.OutputNode(id)?).cast_mut())
    }
}
/// The same LayoutObject handle and descendant bounding box through the
/// frame's borrowed resident view, as Blink's DragController and
/// MouseEventManager read `node->GetLayoutObject()` directly
/// (drag_controller.cc DraggableNode, DragImageForNode / bounding boxes).
impl crate::layout_engine::LayoutOutput<'_> {
    pub fn MouseCoordinateLayout(&self, id: u64) -> Option<NativeMouseCoordinateLayout> {
        let (engine, pass) = self.engine.PointerEngine()?;
        engine.MouseCoordinateLayout(pass, id)
    }
    /// mouse_event.cc:479-522. Borrow the same resident pass as the
    /// target lookup, including its current scroll and transform state.
    pub fn MouseLocalPoint(
        &self,
        object: &NativeMouseCoordinateLayout,
        point: gfx::PointF,
    ) -> Option<gfx::PointF> {
        let (engine, pass) = self.engine.PointerEngine()?;
        Some(engine.MouseLocalPoint(pass, object, point))
    }
    pub fn MouseLayerOrigin(&self, object: &NativeMouseCoordinateLayout) -> Option<(f32, f32)> {
        let (engine, pass) = self.engine.PointerEngine()?;
        Some(engine.MouseLayerOrigin(pass, object))
    }
    pub fn AbsoluteBoundingBoxIncludingDescendants(
        &self,
        object: &NativeMouseCoordinateLayout,
    ) -> gfx::Rect {
        self.engine
            .PointerEngine()
            .map_or_else(Default::default, |(engine, pass)| {
                engine.AbsoluteBoundingBoxIncludingDescendants(pass, object)
            })
    }
}

pub struct NativeRegisteredScrollableArea {
    source: Persistent<crate::internal::layout_scrollable_area::PaintLayerScrollableArea>,
}
impl NativeRegisteredScrollableArea {
    pub fn new(
        source: Persistent<crate::internal::layout_scrollable_area::PaintLayerScrollableArea>,
    ) -> Self {
        assert!(!source.Get().is_null(), "registered area must be live");
        Self { source }
    }

    /// The same ScrollableArea identity used by the user animator registry.
    pub fn Identity(&self) -> usize {
        self.source.Get() as usize
    }
    pub fn ScrollsOverflow(&self) -> bool {
        let area = unsafe { &*self.source.Get() };
        !area.HasBeenDisposed() && area.ScrollsOverflow()
    }
    pub fn ScrollElementId(&self) -> foundation::CompositorElementId {
        unsafe { &*self.source.Get() }.GetScrollElementId()
    }
}
impl LayoutEngine {
    /// LocalFrameView::ViewportWidth (cc4716-4719), reading its resident
    /// LayoutView viewport input. The caller performs source absolute-zoom
    /// integer adjustment, preserving its original rounding.
    pub fn MobileMetricsViewportWidthAndZoom(&self) -> Option<(i32, f32)> {
        let tree = self.GetLayoutTree()?;
        let _scope = self.NativeScrollPassScope();
        let root = tree.Root();
        let view = unsafe {
            DynamicTo::<crate::internal::layout_view::LayoutView>(root as *const _).as_ref()
        }?;
        Some((
            view.GetLayoutSize(
                crate::internal::scroll_types::IncludeScrollbarsInRect::kIncludeScrollbars,
            )
            .width(),
            root.StyleRef().EffectiveZoom(),
        ))
    }
}
