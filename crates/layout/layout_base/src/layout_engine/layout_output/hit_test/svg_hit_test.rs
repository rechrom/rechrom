//! Resident SVG geometry queries for translated Interaction NodeAtPoint.
//! Chromium layout_svg_shape.h:69-99,126-141; layout_svg_shape.cc:300-330,
//! 530-602; layout_svg_container.cc:227-277; layout_svg_root.cc:505-525;
//! layout_svg_viewport_container.cc:94-113. No SVG tree or Path is projected.
use super::NativeHitTestCursor;
use crate::internal::layout_pass_scope::LayoutPassScope;
use foundation::{
    blink_geometry::transforms::affine_transform::AffineTransform,
    native_path::{NativePath, ShapeFillGeometry, ShapeStrokeGeometry},
};
use gfx::RectF;

impl<'a> NativeHitTestCursor<'a> {
    pub fn SvgReferenceBox(
        self,
        geometry: layout_style::style::computed_style_constants::GeometryBox,
    ) -> RectF {
        self.object
            .RequireSvgLayout()
            .ReferenceBox(self.object, geometry)
    }
    pub fn SvgResolveClip(
        self,
        reference: &layout_style::style::reference_clip_path_operation::ReferenceClipPathOperation,
    ) -> Option<Self> {
        let svg = self.object.RequireSvgLayout();
        let pointer = LayoutPassScope::WithSVGResourceTree(|tree| {
            svg.ResolveClip(tree, self.object, reference)
        })
        .expect("resident SVG clip query retains resource-tree scope");
        // ResourceQueryScope borrows the same retained Layout tree as this
        // cursor; the native resolver returns an owner from that tree.
        unsafe { pointer.as_ref() }.map(Self::ForObject)
    }
    pub fn SvgClipUnits(self) -> bool {
        self.object
            .RequireSvgLayout()
            .ClipUsesObjectBoundingBox(self.object)
    }
    pub fn SvgClipTransform(self) -> AffineTransform {
        self.object.RequireSvgLayout().ClipTransform(self.object)
    }
    pub fn IsSvgChild(self) -> bool {
        self.object.IsSVGChild()
    }
    pub fn FirstChild(self) -> Option<Self> {
        unsafe { self.object.SlowFirstChild().as_ref() }.map(Self::ForObject)
    }
    pub fn NextSibling(self) -> Option<Self> {
        unsafe { self.object.NextSibling().as_ref() }.map(Self::ForObject)
    }
    pub fn LockedAncestorPreventingLayout(self) -> bool {
        let mut parent = self.object.Parent();
        while let Some(object) = unsafe { parent.as_ref() } {
            if object.ChildLayoutBlockedByDisplayLock() {
                return true;
            }
            parent = object.Parent();
        }
        false
    }
    /// SVGUseElement::VisibleTargetGraphicsElementForClipping, cc:545-560.
    /// The already built native instance root owns the direct shape/text.
    pub fn SvgIsUse(self) -> bool {
        // IsA<SVGUseElement>(GetNode).
        self.object.GetNode().is_some_and(|node| {
            node.HasTagName(dom_node::persistent_document::DOMNamespace::kSVG, "use")
        })
    }
    pub fn SvgUseClipTarget(self) -> Option<Self> {
        let target = self.FirstChild()?;
        matches!(
            target.Kind(),
            foundation::layout_hit_test::LayoutHitTestKind::SvgShape
                | foundation::layout_hit_test::LayoutHitTestKind::SvgText
        )
        .then_some(target)
    }
    pub fn SvgPath(self) -> Option<&'a dyn NativePath> {
        self.object.RequireSvgLayout().Shape(self.object).GetPath()
    }
    pub fn SvgShapeEmpty(self) -> bool {
        self.object
            .RequireSvgLayout()
            .Shape(self.object)
            .IsShapeEmpty()
    }
    pub fn SvgFillGeometry(self) -> ShapeFillGeometry {
        self.object
            .RequireSvgLayout()
            .Shape(self.object)
            .FillGeometry()
    }
    pub fn SvgStrokeGeometry(self) -> ShapeStrokeGeometry {
        self.object
            .RequireSvgLayout()
            .Shape(self.object)
            .StrokeGeometry()
    }
    pub fn SvgHitTestStrokeBounds(self) -> RectF {
        self.object
            .RequireSvgLayout()
            .Shape(self.object)
            .HitTestStrokeBoundingBox()
    }
    pub fn SvgStrokeWidth(self) -> f32 {
        self.object
            .RequireSvgLayout()
            .Shape(self.object)
            .StrokeWidth()
    }
    pub fn SvgObjectBoundsValid(self) -> bool {
        self.object
            .RequireSvgLayout()
            .IsObjectBoundingBoxValid(self.object)
    }
    pub fn SvgObjectBoundingBox(self) -> RectF {
        self.object
            .RequireSvgLayout()
            .ObjectBoundingBox(self.object)
    }
    pub fn SvgDecoratedBoundingBox(self) -> RectF {
        self.object
            .RequireSvgLayout()
            .DecoratedBoundingBox(self.object)
    }
    pub fn SvgFilteredDecoratedBoundingBox(self) -> RectF {
        let svg = self.object.RequireSvgLayout();
        LayoutPassScope::WithSVGResourceTree(|tree| svg.FilteredBounds(tree, self.object))
            .expect("resident SVG filter query retains resource-tree scope")
    }
    pub fn SvgHasPaintServer(self, stroke: bool) -> bool {
        let svg = self.object.RequireSvgLayout();
        LayoutPassScope::WithSVGResourceTree(|tree| svg.HasPaintServer(tree, self.object, stroke))
            .expect("resident SVG paint-server query retains resource-tree scope")
    }
    pub fn SvgLocalToParentTransform(self) -> AffineTransform {
        self.object
            .RequireSvgLayout()
            .LocalToParentTransform(self.object)
    }
    pub fn SvgRootContentTransform(self) -> AffineTransform {
        self.object
            .RequireSvgLayout()
            .LocalToParentTransform(self.object)
    }
    pub fn SvgViewport(self) -> (RectF, AffineTransform) {
        self.object.RequireSvgLayout().Viewport(self.object)
    }
    /// SVGLayoutSupport::IsOverflowHidden (cc:231-235) intentionally reads X.
    pub fn SvgOverflowHidden(self) -> bool {
        matches!(
            self.Style().OverflowX(),
            style_values::EOverflow::kHidden
                | style_values::EOverflow::kClip
                | style_values::EOverflow::kScroll
        )
    }
    pub fn HasClipPath(self) -> bool {
        self.object.HasClipPath()
    }
    pub fn IsSvgForeignObject(self) -> bool {
        self.object.IsSVGForeignObject()
    }
}
