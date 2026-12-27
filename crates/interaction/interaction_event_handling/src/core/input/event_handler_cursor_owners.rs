// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/event_handler.cc:174-252,485-854
// Source: third_party/blink/renderer/core/style/cursor_data.h;
// core/style/style_fetched_image.cc:107-182; platform/graphics/image.cc:396-430
//
// The owners EventHandler::SelectCursor reads, as Blink's cursor selection
// reads them: the HitTestResult's inner node and scrollbar, the node's
// LayoutObject, its enclosing PaintLayer / LayoutBox and ScrollableArea, the
// cursor list of the ComputedStyle and each cursor's StyleImage. Each borrows
// interaction_hit_testing's DOM node handle and Layout's resident objects; no
// cursor list, style or layout state is copied.

#![allow(non_snake_case)]

use super::event_handler_cursor as source;
use super::event_handler_cursor::CursorComputedStyle;
use foundation::{ Persistent};
use image_resource::{DocumentImageBitmapRequest, ImmutableImageBitmap};
use interaction_hit_testing::core::{
    dom::node::{HitTestDiagnostics, NodeContext, ResidentCursorCapability, ResidentCursorImageFailure},
    dom::node_hit_test,
    layout::hit_test_result::{HitTestNode as Node, HitTestResult},
};
use layout::queries::hit_test::{LayoutBox, LayoutBoxModelObject, LayoutObject};
use layout_style::style::{
    computed_style::ComputedStyle, cursor_data::CursorData as StyleCursorData,
    forward::ImageResourceContent, style_image::StyleImage,
};
use std::{cell::Cell, rc::Rc, sync::Arc};

/// The diagnostics of the query whose nodes a cursor reads.
pub type CursorGap = Rc<HitTestDiagnostics>;

#[derive(Clone, Copy)]
enum CursorScrollableAreaKind {
    Own,
    Enclosing,
    View,
}
/// The PaintLayerScrollableArea of a hit LayoutObject (its own, its
/// enclosing layer's, or its LayoutView's).
pub struct CursorScrollableArea {
    node: Node,
    kind: CursorScrollableAreaKind,
}
impl CursorScrollableArea {
    fn Native(&self) -> Option<&layout::object::PaintLayerScrollableArea> {
        let object = self.node.GetLayoutObject()?;
        let object: &LayoutBoxModelObject = match self.kind {
            CursorScrollableAreaKind::Enclosing => {
                unsafe { object.EnclosingLayer().as_ref() }?.GetLayoutObject()
            }
            CursorScrollableAreaKind::Own => {
                unsafe { foundation::DynamicTo::<LayoutBoxModelObject>(object).as_ref() }?
            }
            CursorScrollableAreaKind::View => {
                let view: &LayoutObject = unsafe { object.View().as_ref() }?;
                unsafe { foundation::DynamicTo::<LayoutBoxModelObject>(view).as_ref() }?
            }
        };
        unsafe { object.GetScrollableArea().as_ref() }
    }
    pub fn IsAbsolutePointInResizeControlForPointer(&self, point: source::Point) -> bool {
        self.Native().is_some_and(|area| {
            area.IsAbsolutePointInResizeControl(
                &gfx::Point::new(point.x, point.y),
                layout::values::ResizerHitTestType::kResizerForPointer,
            )
        })
    }
    pub fn ScrollCornerStyle(&self) -> Option<&dyn CursorComputedStyle> {
        self.Native()?.ScrollCornerStyle().map(|_| self as _)
    }
}
/// LayoutObject::EnclosingLayer() and that PaintLayer's LayoutBox.
pub struct CursorPaintLayer {
    node: Node,
    area: CursorScrollableArea,
}
impl CursorPaintLayer {
    fn Box(&self) -> Option<&LayoutBox> {
        unsafe { self.node.GetLayoutObject()?.EnclosingLayer().as_ref() }
            .and_then(|layer| unsafe { layer.GetLayoutBox().as_ref() })
    }
    pub fn GetScrollableArea(&self) -> Option<&CursorScrollableArea> {
        self.area.Native().map(|_| &self.area)
    }
    pub fn GetLayoutBox(&self) -> &Self {
        self
    }
    // LayoutBox::StyleRef.
    pub fn StyleRef(&self) -> &dyn CursorComputedStyle {
        self
    }
    pub fn ShouldPlaceBlockDirectionScrollbarOnLogicalLeft(&self) -> bool {
        self.Box()
            .is_some_and(|box_| box_.ShouldPlaceBlockDirectionScrollbarOnLogicalLeft())
    }
}

/// A hit Node as EventHandler's cursor policy reads it; GetLayoutObject()
/// is the same node read through its LayoutObject, and AsHTMLInputElement()
/// the same node read as an HTMLInputElement.
pub struct CursorNode {
    node: Node,
    layer: CursorPaintLayer,
    area: CursorScrollableArea,
    view_area: CursorScrollableArea,
}
impl CursorNode {
    fn new(node: Node) -> Self {
        Self {
            layer: CursorPaintLayer {
                node: node.clone(),
                area: CursorScrollableArea {
                    node: node.clone(),
                    kind: CursorScrollableAreaKind::Enclosing,
                },
            },
            area: CursorScrollableArea {
                node: node.clone(),
                kind: CursorScrollableAreaKind::Own,
            },
            view_area: CursorScrollableArea {
                node: node.clone(),
                kind: CursorScrollableAreaKind::View,
            },
            node,
        }
    }
    pub fn IsLink(&self) -> bool {
        // Node::IsLink is a Node member; it is read for every node kind.
        self.node
            .Read(|document, index| document.IsLinkForEditing(index))
            .unwrap_or(false)
    }
    pub fn AsHTMLInputElement(&self) -> Option<&Self> {
        self.node.IsHTMLElement("input").then_some(self)
    }
    pub fn IsEditable(&self) -> bool {
        self.node.IsEditable()
    }
    pub fn IsTextNode(&self) -> bool {
        self.node.IsTextNode()
    }
    // Source node.cc:2038-2063: a locked ancestor forces the style and
    // layout-tree update before the selection policy is read again.
    pub fn CanStartSelection(&self) -> bool {
        node_hit_test::CanStartSelection(&self.node.SelectionFacts()).unwrap_or_else(|_| {
            let element = if self.node.IsElementNode() {
                Some(self.node.clone())
            } else {
                self.node.FlatTreeParentElement()
            };
            if let Some(element) = element {
                self.node
                    .Context()
                    .editing
                    .as_ref()
                    .expect("resident selection lifecycle")
                    .UpdateSelectionStyleTree(element.Id());
            }
            node_hit_test::CanStartSelectionAfterLayoutTreeUpdate(&self.node.SelectionFacts())
        })
    }
    pub fn IsHTMLAreaElement(&self) -> bool {
        self.node.IsHTMLElement("area")
    }
    pub fn GetLayoutObject(&self) -> Option<&Self> {
        self.node.GetLayoutObject().map(|_| self)
    }
    pub fn GetComputedStyle(&self) -> Option<&dyn CursorComputedStyle> {
        self.node.WithStyle(|_| ()).map(|_| self as _)
    }
    // HTMLAreaElement::ImageElement.
    pub fn ImageElement(&self) -> Option<Self> {
        self.node.ImageElement().map(Self::new)
    }
    // HTMLInputElement::FormControlType.
    pub fn FormControlType(&self) -> source::CursorFormControlType {
        if self
            .node
            .FastGetAttribute("type")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("image"))
        {
            source::CursorFormControlType::kInputImage
        } else {
            source::CursorFormControlType::kOther
        }
    }
    // LayoutObject members.
    pub fn EnclosingLayer(&self) -> &CursorPaintLayer {
        &self.layer
    }
    pub fn GetScrollableArea(&self) -> Option<&CursorScrollableArea> {
        self.area.Native().map(|_| &self.area)
    }
    pub fn IsDocumentElement(&self) -> bool {
        self.node
            .GetLayoutObject()
            .is_some_and(|object| object.IsDocumentElement())
    }
    // LayoutObject::View()->GetScrollableArea().
    pub fn ViewScrollableArea(&self) -> Option<&CursorScrollableArea> {
        self.view_area.Native().map(|_| &self.view_area)
    }
    // LayoutObject::GetCursor, the LayoutObject virtual override.
    pub fn GetCursor(&self, point: source::PointF) -> source::CursorDirective {
        use layout::queries::hit_test::CursorDirective as Native;
        match self
            .node
            .GetLayoutObject()
            .expect("native cursor LayoutObject")
            .CursorForLocalPoint(gfx::PointF::new(point.x, point.y))
        {
            Native::kSetCursorBasedOnStyle => source::CursorDirective::kSetCursorBasedOnStyle,
            Native::kDoNotSetCursor => source::CursorDirective::kDoNotSetCursor,
            Native::kSetCursor => {
                self.node
                    .Diagnostics()
                    .Gap(ResidentCursorCapability::CursorImage);
                source::CursorDirective::kDoNotSetCursor
            }
        }
    }
    pub fn StyleRef(&self) -> &dyn CursorComputedStyle {
        self
    }
}

// The style read of each of the four owners (node, enclosing LayoutBox,
// scrollbar part, scroll corner) behind their CursorComputedStyle.
trait CursorStyleOwner {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T>;
    fn ImageGap(&self) -> CursorGap;
}
impl CursorStyleOwner for CursorNode {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        self.node.WithStyle(read)
    }
    fn ImageGap(&self) -> CursorGap {
        self.node.Context().diagnostics.clone()
    }
}
impl CursorStyleOwner for CursorPaintLayer {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        self.Box().map(|box_| read(box_.StyleRef()))
    }
    fn ImageGap(&self) -> CursorGap {
        self.node.Context().diagnostics.clone()
    }
}
// Source event_handler.cc:215-252; custom_scrollbar.cc:426-449. Each
// style read borrows the canonical part style; no cursor list is copied.
pub struct CursorScrollbar {
    owner: Persistent<layout::object::Scrollbar>,
    part: Cell<u32>,
    gap: CursorGap,
}
impl CursorScrollbar {
    fn Native(&self) -> &layout::object::Scrollbar {
        unsafe { &*self.owner.Get() }
    }
    pub fn IsCustomScrollbar(&self) -> bool {
        self.Native().IsCustomScrollbar()
    }
    pub fn HoveredPart(&self) -> u32 {
        self.Native().HoveredPart() as u32
    }
    pub fn GetScrollbarPartStyleForCursor(&self, part: u32) -> Option<&dyn CursorComputedStyle> {
        self.Native().GetScrollbarPartStyleForCursor(part)?;
        self.part.set(part);
        Some(self)
    }
}
impl CursorStyleOwner for CursorScrollbar {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        self.Native()
            .GetScrollbarPartStyleForCursor(self.part.get())
            .map(read)
    }
    fn ImageGap(&self) -> CursorGap {
        self.gap.clone()
    }
}
impl CursorStyleOwner for CursorScrollableArea {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        self.Native()?.ScrollCornerStyle().map(read)
    }
    fn ImageGap(&self) -> CursorGap {
        self.node.Context().diagnostics.clone()
    }
}
fn SourceCursor(style: &ComputedStyle) -> style_values::ECursor {
    style.Cursor()
}
// One CursorComputedStyle per CursorStyleOwner.
macro_rules! impl_cursor_computed_style {
    ($($T:ty),* $(,)?) => { $(
impl CursorComputedStyle for $T {
    fn Cursors(&self) -> Option<Box<dyn Iterator<Item = CursorData<'_>> + '_>> {
        let cursors = self.WithCompiledStyle(|style| style.Cursors())?;
        // The canonical list is retained by the native ComputedStyle owner
        // borrowed for this synchronous query. No style/layout update occurs
        // while EventHandler iterates the list; each CursorData borrows the
        // original entry and only records missing capabilities if visited.
        let cursors = unsafe { cursors.as_ref() }?;
        let gap = self.ImageGap();
        Some(Box::new(
            cursors
                .iter()
                .map(move |cursor| CursorData::new(cursor, gap.clone())),
        ))
    }
    fn Cursor(&self) -> style_values::ECursor {
        self.WithCompiledStyle(SourceCursor)
            .unwrap_or(style_values::ECursor::kAuto)
    }
    fn IsHorizontalWritingMode(&self) -> bool {
        self.WithCompiledStyle(|style| style.IsHorizontalWritingMode())
            .unwrap_or(true)
    }
    fn UsedResize(&self) -> style_values::EResize {
        self.WithCompiledStyle(|style| style.UsedResize())
            .unwrap_or(style_values::EResize::kNone)
    }
    fn ColorSchemeFlagsIsNormal(&self) -> bool {
        self.WithCompiledStyle(|style| style.ColorSchemeFlagsIsNormal())
            .unwrap_or(true)
    }
    fn DarkColorScheme(&self) -> bool {
        self.WithCompiledStyle(|style| style.DarkColorScheme())
            .unwrap_or(false)
    }
}
    )* };
}
impl_cursor_computed_style!(CursorNode, CursorPaintLayer, CursorScrollbar, CursorScrollableArea);

/// The HitTestResult facts SelectCursor reads, over the result's own nodes.
pub struct CursorHitTestResult {
    scrollbar: Option<CursorScrollbar>,
    node: Option<CursorNode>,
    local: foundation::PhysicalOffset,
    over_link: bool,
    over_corner: bool,
}
impl CursorHitTestResult {
    /// The result's nodes, read under `context` (a cursor query's own
    /// diagnostics) or under the hit test's when None.
    pub fn ForResult(
        result: &HitTestResult<'_, ()>,
        context: Option<&Rc<NodeContext>>,
    ) -> (Self, CursorGap) {
        let node = result.InnerPossiblyPseudoHit().map(|node| match context {
            Some(context) => node.WithContext(context.clone()),
            None => node,
        });
        let gap = match (context, node.as_ref()) {
            (Some(context), _) => context.diagnostics.clone(),
            (None, Some(node)) => node.Context().diagnostics.clone(),
            (None, None) => Rc::new(HitTestDiagnostics::default()),
        };
        let scrollbar = result.GetScrollbar().map(|bar| CursorScrollbar {
            owner: bar.Owner().clone(),
            part: Cell::new(0),
            gap: gap.clone(),
        });
        (
            Self {
                scrollbar,
                node: node.map(CursorNode::new),
                local: *result.LocalPoint(),
                over_link: result.IsOverLink(),
                over_corner: result.IsOverScrollCorner(),
            },
            gap,
        )
    }
    pub fn InnerPossiblyPseudoNode(&self) -> Option<&CursorNode> {
        self.node.as_ref()
    }
    pub fn GetScrollbar(&self) -> Option<&CursorScrollbar> {
        self.scrollbar.as_ref()
    }
    pub fn IsOverScrollCorner(&self) -> bool {
        self.over_corner
    }
    pub fn IsOverLink(&self) -> bool {
        self.over_link
    }
    pub fn LocalPoint(&self) -> source::PointF {
        source::PointF {
            x: self.local.left.ToFloat(),
            y: self.local.top.ToFloat(),
        }
    }
}

// Source: cursor_data.h. One entry of the ComputedStyle's cursor list; a
// preceding usable image prevents later fallbacks from being visited.
pub struct CursorData<'a> {
    data: &'a StyleCursorData,
    image: Option<CursorStyleImage<'a>>,
}
impl<'a> CursorData<'a> {
    fn new(data: &'a StyleCursorData, gap: CursorGap) -> Self {
        Self {
            data,
            image: unsafe { data.GetImage().as_ref() }.map(|image| CursorStyleImage {
                image,
                content: unsafe { image.CachedImage().as_ref() }
                    .map(|content| CursorImageContent { content, gap }),
            }),
        }
    }
    pub fn GetImage(&self) -> Option<&CursorStyleImage<'a>> {
        self.image.as_ref()
    }
    pub fn HotSpot(&self) -> source::Point {
        let point = self.data.HotSpot();
        source::Point {
            x: point.x(),
            y: point.y(),
        }
    }
    pub fn HotSpotSpecified(&self) -> bool {
        self.data.HotSpotSpecified()
    }
}
// Source: style_fetched_image.cc:107-182. The cursor's StyleImage.
pub struct CursorStyleImage<'a> {
    image: &'a StyleImage,
    content: Option<CursorImageContent<'a>>,
}
impl<'a> CursorStyleImage<'a> {
    pub fn CanRender(&self) -> bool {
        self.image.CanRender() && self.content.is_some()
    }
    pub fn CachedImage(&self) -> Option<&CursorImageContent<'a>> {
        self.content.as_ref()
    }
    pub fn ImageScaleFactor(&self) -> f32 {
        self.image.ImageScaleFactor()
    }
    // The image owner computes concrete object size, respecting orientation.
    pub fn ImageSize(&self, multiplier: f32, default: source::SizeF) -> Option<source::SizeF> {
        if let Some(content) = self
            .content
            .as_ref()
            .filter(|content| content.content.image.IsDocumentImage())
        {
            // StyleFetchedImage::ImageSize uses the SVG owner's optional
            // intrinsic dimensions and aspect ratio, never the compatibility
            // width/height of its last paint snapshot. The owner also applies
            // the real Content-DPR; image-set override does not size SVGs.
            return match content
                .content
                .resource
                .ConcreteImageSize(multiplier, (default.width, default.height))
            {
                Ok(Some((width, height))) => Some(source::SizeF { width, height }),
                Ok(None) => {
                    content.Failure(std::io::Error::new(
                        std::io::ErrorKind::Unsupported,
                        "SVG image owner did not publish concrete sizing",
                    ));
                    None
                }
                Err(error) => {
                    content.Failure(error);
                    None
                }
            };
        }
        let size = self.image.ImageSize(
            multiplier,
            &gfx::SizeF::new(default.width, default.height),
            foundation::RespectImageOrientationEnum::kRespectImageOrientation,
        );
        Some(source::SizeF {
            width: size.width(),
            height: size.height(),
        })
    }
}
// Source: image_resource_content.h. The StyleImage's cached image resource;
// it retains the resource's real immutable current frame.
pub struct CursorImageContent<'a> {
    content: &'a ImageResourceContent,
    gap: CursorGap,
}
impl CursorImageContent<'_> {
    fn Failure(&self, error: std::io::Error) {
        self.gap.ImageFailure(ResidentCursorImageFailure {
            resource_id: self.content.image.id,
            kind: error.kind(),
            message: error.to_string(),
        });
    }
    fn Bitmap(&self, request: Option<DocumentImageBitmapRequest>) -> Option<ImmutableImageBitmap> {
        match self.content.resource.BitmapForCurrentFrame(request) {
            Ok(bitmap) => Some(bitmap),
            Err(error) => {
                self.Failure(error);
                None
            }
        }
    }
    // ImageResourceContent::GetImage.
    pub fn GetImage(&self) -> &dyn source::CursorImage {
        self
    }
}
impl source::CursorImage for CursorImageContent<'_> {
    fn IsSVGImage(&self) -> bool {
        self.content.image.IsDocumentImage()
    }
    fn SizeRespectingOrientation(&self) -> source::Size {
        let image = &self.content.image;
        let (width, height) = image
            .orientation
            .oriented_size(image.width as f64, image.height as f64);
        source::Size {
            width: width as i32,
            height: height as i32,
        }
    }
    fn GetHotSpot(&self) -> Option<source::Point> {
        // BitmapImage::GetHotSpot, bitmap_image.cc:214-215. The immutable
        // snapshot retains the same selected frame and decoder metadata.
        self.content.image.hot_spot.map(|point| source::Point {
            x: point.x,
            y: point.y,
        })
    }
    fn RectContains(&self, point: source::Point) -> bool {
        Contains(self.SizeRespectingOrientation(), point)
    }
    fn AsBitmapForCurrentFrameRespectingOrientation(&self) -> Option<Arc<source::CursorBitmap>> {
        self.Bitmap(None).map(Arc::new)
    }
    fn SVGImageForContainer(
        &self,
        size: source::SizeF,
        scale: f32,
        scheme: source::ColorScheme,
    ) -> Option<Rc<dyn source::CursorImage>> {
        let bitmap = self.Bitmap(Some(DocumentImageBitmapRequest {
            width: size.width,
            height: size.height,
            zoom: scale,
            preferred_color_scheme: if scheme == source::ColorScheme::kDark {
                1
            } else {
                0
            },
        }))?;
        Some(Rc::new(ContainerImage {
            bitmap: Arc::new(bitmap),
        }))
    }
}
// SVGImageForContainer retains the actual raster producer's completed bitmap.
// Keeping SVG identity is required by EventHandler's large-cursor scale policy.
struct ContainerImage {
    bitmap: Arc<ImmutableImageBitmap>,
}
impl source::CursorImage for ContainerImage {
    fn IsSVGImage(&self) -> bool {
        true
    }
    fn SizeRespectingOrientation(&self) -> source::Size {
        source::CursorBitmapSize(self.bitmap.as_ref())
    }
    fn GetHotSpot(&self) -> Option<source::Point> {
        None
    }
    fn RectContains(&self, point: source::Point) -> bool {
        Contains(self.SizeRespectingOrientation(), point)
    }
    fn AsBitmapForCurrentFrameRespectingOrientation(&self) -> Option<Arc<source::CursorBitmap>> {
        Some(self.bitmap.clone())
    }
    fn SVGImageForContainer(
        &self,
        _: source::SizeF,
        _: f32,
        _: source::ColorScheme,
    ) -> Option<Rc<dyn source::CursorImage>> {
        None
    }
}
fn Contains(size: source::Size, point: source::Point) -> bool {
    point.x >= 0 && point.y >= 0 && point.x < size.width && point.y < size.height
}

/// WebViewImpl::BestTapNode + Node::IsLinkHighlightCandidate. Resolve the
/// hit synchronously, while its LayoutObject and document are still live.
/// An explicit non-hand cursor stops inheritance, even inside a link.
pub fn BestTapNode(hit: &super::event_handler::HitTestResult) -> Option<u64> {
    use style_values::ECursor;
    let mut node = Node::ForNode(
        hit.InnerNodeDocument()?,
        *hit.InnerNode()?,
        hit.InnerLayoutObject(),
    );
    while node.GetLayoutObject().is_none() {
        node = node.FlatTreeParentElement()?;
    }
    if node.IsEditable() {
        return None;
    }
    let mut best = None;
    let mut default_cursor = false;
    loop {
        if node.GetLayoutObject().is_some() {
            // Touch feedback for push buttons follows WebKit's control
            // behavior. The UA sheet gives them (and their labels) a
            // default cursor even when the page replaces the native face.
            let button = node.IsHTMLElement("button")
                || (node.IsHTMLElement("input")
                    && node.FastGetAttribute("type").is_some_and(|kind| {
                        ["button", "submit", "reset", "image"]
                            .iter()
                            .any(|t| kind.eq_ignore_ascii_case(t))
                    }));
            if button {
                if node.Read(|doc, i| doc.IsDisabledFormControl(i))? {
                    return None;
                }
                best = Some(node);
                break;
            }
            let candidate = match node.WithStyle(SourceCursor)? {
                ECursor::kDefault => {
                    default_cursor = true;
                    false
                }
                _ if default_cursor => break,
                ECursor::kPointer => true,
                ECursor::kAuto => source::EventHandlerCursorPolicy::UsesHandCursor(Some(
                    &CursorNode::new(node.clone()),
                )),
                _ => break,
            };
            if candidate {
                best = (!node.IsTextNode()).then(|| node.clone());
            }
        }
        let Some(parent) = node.FlatTreeParentElement() else {
            break;
        };
        node = parent;
    }
    // LinkHighlight::SetTapHighlight: a transparent color opts out
    // entirely, including scheduling and allocation of the effect.
    let best = best?;
    let visible = best.WithStyle(|style| {
        style
            .TapHighlightColor()
            .Resolve(style.GetCurrentColor(None), style.UsedColorScheme(), None)
            .Alpha()
            > 0.0
    })?;
    visible.then(|| best.Id())
}
