//! SVGLayoutSupport::ApplyFiltersToRect, svg_layout_support.cc:87-103.
//! Native SVG resource clients share the existing translated FilterEffect
//! forward mapper with Paint. The filter data is the client's
//! LayoutSVGResourceFilter::FilterData (shared by `Arc`); the resolved
//! geometry is cached by that data's identity.
use foundation::{ paint_rect::PaintRect};
use layout_base::{
    internal::{layout_object::LayoutObject, paint_input::SvgFilterGraph},
    svg_filter_geometry::{
        map_svg_filter_forward_bounds, resolve_svg_filter_geometry, ResolvedSvgFilterGeometry,
    },
};
use std::{cell::RefCell, sync::Arc};
#[derive(Default)]
pub struct SvgEffectBoundsCache {
    entry: RefCell<Option<Entry>>,
}
struct Entry {
    graph: Arc<SvgFilterGraph>,
    reference: PaintRect,
    viewport: PaintRect,
    geometry: ResolvedSvgFilterGeometry,
}
fn paint(r: gfx::RectF) -> PaintRect {
    PaintRect {
        x: r.x() as f64,
        y: r.y() as f64,
        width: r.width() as f64,
        height: r.height() as f64,
    }
}
fn native(r: PaintRect) -> gfx::RectF {
    gfx::RectF::new(
        gfx::PointF::new(r.x as f32, r.y as f32),
        gfx::SizeF::new(r.width as f32, r.height as f32),
    )
}
impl SvgEffectBoundsCache {
    pub fn ApplyFiltersToRect(
        &self,
        _tree: &layout_base::internal::layout_object_builder::LayoutObjectTree,
        object: &LayoutObject,
        mut rect: gfx::RectF,
    ) -> gfx::RectF {
        if !object.StyleRef().HasFilter() {
            return rect;
        }
        if object.NeedsPaintPropertyUpdate() {
            return gfx::RectF::from(foundation::InfiniteIntRect());
        }
        let mut reference = crate::svg_resources::ReferenceBoxForEffects(
            object,
            layout_style::style::computed_style_constants::GeometryBox::kFillBox,
        );
        if object.IsSVGForeignObject() {
            let zoom = object.StyleRef().EffectiveZoom();
            reference = gfx::RectF::new(
                gfx::PointF::default(),
                gfx::SizeF::new(reference.width() * zoom, reference.height() * zoom),
            );
        }
        // UnionEvenIfEmpty, as required by the source SVG filter gate.
        let left = rect.x().min(reference.x());
        let top = rect.y().min(reference.y());
        rect = gfx::RectF::new(
            gfx::PointF::new(left, top),
            gfx::SizeF::new(
                rect.right().max(reference.right()) - left,
                rect.bottom().max(reference.bottom()) - top,
            ),
        );
        let viewport = crate::svg_viewport::ResolveViewport(object);
        let viewport = PaintRect {
            x: 0.,
            y: 0.,
            width: viewport.width() as f64,
            height: viewport.height() as f64,
        };
        for operation in object.StyleRef().Filter().Operations() {
            let operation = unsafe { &*operation.Get() };
            if operation.GetType()
                != layout_style::style::filter_operation::OperationType::kReference
            {
                rect = operation.MapRect(&rect);
                continue;
            }
            let reference_op = unsafe {
                &*(operation as *const _
                    as *const layout_style::style::filter_operation::ReferenceFilterOperation)
            };
            // SVGResources::GetFilter (live TreeScope lookup with the cycle
            // check) and the client's filter data.
            let Some(graph) = crate::svg_resources::GetFilter(object, reference_op)
                .and_then(|filter| filter.FilterData(object, reference))
            else {
                continue;
            };
            // A graph the filter builder could not lower contributes no
            // effect, as a reference Filter without a LastEffect maps nothing
            // (filter_effect_builder.cc:382-404); Paint skips the same
            // reference (PropertyFilterOperations::from_authored).
            if graph.unsupported.is_some() {
                continue;
            }
            let reference = paint(reference);
            let mut entry = self.entry.borrow_mut();
            if !entry.as_ref().is_some_and(|e| {
                Arc::ptr_eq(&e.graph, &graph) && e.reference == reference && e.viewport == viewport
            }) {
                let geometry = resolve_svg_filter_geometry(&graph, reference, Some(viewport), 1.);
                *entry = Some(Entry {
                    graph: graph.clone(),
                    reference,
                    viewport,
                    geometry,
                });
            }
            let geometry = &entry.as_ref().unwrap().geometry;
            if geometry.filter_region.is_empty() || geometry.primitives.is_empty() {
                continue;
            }
            rect = native(map_svg_filter_forward_bounds(&graph, geometry, paint(rect)));
        }
        rect
    }
}
