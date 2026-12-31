//! SVG virtual dispatch follows the package that constructed the object.
use super::*;
use crate::internal::svg_layout_engine::ISvgLayoutEngine;

impl LayoutObject {
    pub fn SvgLayout(&self) -> Option<&dyn ISvgLayoutEngine> {
        unsafe { self.FactorySet().as_ref() }?.svg.as_deref()
    }

    pub fn RequireSvgLayout(&self) -> &dyn ISvgLayoutEngine {
        self.SvgLayout().unwrap_or_else(|| {
            std::panic::panic_any(foundation::UnsupportedLayout::new(
                "SVG layout module is not installed",
            ))
        })
    }

    // The immutable factory set is owned by the tree independently of the
    // mutable object. No engine handle is cloned during virtual dispatch.
    pub(crate) fn UpdateSvg<R>(
        &mut self,
        update: impl FnOnce(&dyn ISvgLayoutEngine, &mut Self) -> R,
    ) -> R {
        let engine = unsafe { self.FactorySet().as_ref() }
            .and_then(|set| set.svg.as_deref())
            .expect("SVG object retains its factory");
        update(engine, self)
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:540-543
    #[inline(never)]
    pub fn UpdateSVGLayout(&mut self, info: &SVGLayoutInfo) -> SVGLayoutResult {
        self.CheckIsNotDestroyed();
        self.UpdateSvg(|svg, object| svg.UpdateObject(object, info))
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:545-548
    #[inline]
    pub fn ObjectBoundingBox(&self) -> gfx::RectF {
        self.CheckIsNotDestroyed();
        self.RequireSvgLayout().ObjectBoundingBox(self)
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:550-553
    #[inline]
    pub fn StrokeBoundingBox(&self) -> gfx::RectF {
        self.CheckIsNotDestroyed();
        self.RequireSvgLayout().StrokeBoundingBox(self)
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:555-558
    #[inline]
    pub fn DecoratedBoundingBox(&self) -> gfx::RectF {
        self.CheckIsNotDestroyed();
        self.RequireSvgLayout().DecoratedBoundingBox(self)
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:560-563
    #[inline]
    pub fn VisualRectInLocalSVGCoordinates(&self) -> gfx::RectF {
        self.CheckIsNotDestroyed();
        if self.IsSVGHiddenContainer() {
            return gfx::RectF::default();
        }
        std::process::abort();
    }

    // cpp: layoutng/internal/layout_object_core_services.cc:565-568
    #[inline]
    pub fn LocalSVGTransform(&self) -> AffineTransform {
        self.CheckIsNotDestroyed();
        if self.IsSVGChild() {
            if let Some(svg) = self.SvgLayout() {
                return svg.LocalToParentTransform(self);
            }
        }
        AffineTransform::default()
    }
}
