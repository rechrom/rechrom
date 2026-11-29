//! EventHandler cursor selection (event_handler.cc:525-854) over concrete
//! hit-test results. The hit nodes are interaction_hit_testing's DOM node
//! handles; this file only projects them into EventHandler's cursor policy
//! (core/input/event_handler_cursor.rs, whose own port model goes with the
//! EventHandler rewrite, C8b). HitTestingUnit runs the queries below.
//! Native window cursor creation stays with the host.
use paint::PaintLayerQueries as _;
use layout::paint_input::ECursor as StyleCursor;

pub use interaction_hit_testing::core::dom::node::{
    ResidentCursorCapability, ResidentCursorImageFailure,
};
pub use interaction_hit_testing::resident::child_frame_query::{
    PreparedLocalChildFrameQueries, UnavailableLocalChildFrameQueries,
};
pub use interaction_hit_testing::resident::dom_nodes::ResidentDOMNodes;

/// A resident query requires the translated source owners. A missing owner is
/// reported explicitly and never falls through to compatibility hit testing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidentCursorError {
    PrePaintNotReady,
    MissingSourceLayer,
    MissingSourceCursor,
    LayerIdentityMismatch,
    HitTest(interaction_hit_testing::resident::query_services::ResidentQueryError),
    MissingScrollOwner,
    MissingFrameGeometry,
    MissingHostCursorMetrics,
    Unsupported(ResidentCursorCapability),
}

pub type ResidentCursorHitResult =
    interaction_hit_testing::core::layout::hit_test_result::HitTestResult<'static, ()>;

struct ResidentCursorLocation(foundation::PhysicalOffset);
impl crate::core::input::event_handler_cursor::CursorHitTestLocation for ResidentCursorLocation {
    fn Point(&self) -> crate::core::input::event_handler_cursor::PointF {
        crate::core::input::event_handler_cursor::PointF {
            x: self.0.left.ToFloat(),
            y: self.0.top.ToFloat(),
        }
    }
}

use crate::core::input::event_handler_cursor as source_cursor;
use foundation::{gfx, Persistent};
use interaction_hit_testing::core::{
    dom::node::{HitTestDiagnostics, Node, NodeContext},
    dom::node_hit_test,
};
use layout::output::LayoutOutput;
use layout::paint::PaintFragmentCursor;
use layout::views::hit_test::{LayoutBox, LayoutBoxModelObject, LayoutObject};
use layout_style::style::computed_style::ComputedStyle;
use std::{cell::Cell, rc::Rc};

/// The diagnostics of the query whose nodes a cursor reads.
pub(super) type CursorGap = Rc<HitTestDiagnostics>;

#[derive(Clone, Copy)]
enum NativeCursorAreaKind {
    Own,
    Enclosing,
    View,
}
struct NativeCursorArea {
    node: Node,
    kind: NativeCursorAreaKind,
}
impl NativeCursorArea {
    fn Native(&self) -> Option<&layout::scroll::PaintLayerScrollableArea> {
        let object = self.node.GetLayoutObject()?;
        let object: &LayoutBoxModelObject = match self.kind {
            NativeCursorAreaKind::Enclosing => {
                unsafe { object.EnclosingLayer().as_ref() }?.GetLayoutObject()
            }
            NativeCursorAreaKind::Own => {
                unsafe { foundation::DynamicTo::<LayoutBoxModelObject>(object).as_ref() }?
            }
            NativeCursorAreaKind::View => {
                let view: &LayoutObject = unsafe { object.View().as_ref() }?;
                unsafe { foundation::DynamicTo::<LayoutBoxModelObject>(view).as_ref() }?
            }
        };
        unsafe { object.GetScrollableArea().as_ref() }
    }
}
impl source_cursor::CursorScrollableArea for NativeCursorArea {
    fn IsAbsolutePointInResizeControlForPointer(&self, point: source_cursor::Point) -> bool {
        self.Native().is_some_and(|area| {
            area.IsAbsolutePointInResizeControl(
                &gfx::Point::new(point.x, point.y),
                layout::scroll::ResizerHitTestType::kResizerForPointer,
            )
        })
    }
    fn ScrollCornerStyle(&self) -> Option<&dyn source_cursor::CursorComputedStyle> {
        self.Native()?.ScrollCornerStyle().map(|_| self as _)
    }
}
struct NativeCursorLayer {
    node: Node,
    area: NativeCursorArea,
}
impl NativeCursorLayer {
    fn Box(&self) -> Option<&LayoutBox> {
        unsafe { self.node.GetLayoutObject()?.EnclosingLayer().as_ref() }
            .and_then(|layer| unsafe { layer.GetLayoutBox().as_ref() })
    }
}
impl source_cursor::CursorPaintLayer for NativeCursorLayer {
    fn GetScrollableArea(&self) -> Option<&dyn source_cursor::CursorScrollableArea> {
        self.area.Native().map(|_| &self.area as _)
    }
    fn GetLayoutBox(&self) -> &dyn source_cursor::CursorLayoutBox {
        self
    }
}
impl source_cursor::CursorLayoutBox for NativeCursorLayer {
    fn StyleRef(&self) -> &dyn source_cursor::CursorComputedStyle {
        self
    }
    fn ShouldPlaceBlockDirectionScrollbarOnLogicalLeft(&self) -> bool {
        self.Box()
            .is_some_and(|box_| box_.ShouldPlaceBlockDirectionScrollbarOnLogicalLeft())
    }
}

/// A hit node as EventHandler's cursor policy reads it.
struct CursorNode {
    node: Node,
    layer: NativeCursorLayer,
    area: NativeCursorArea,
    view_area: NativeCursorArea,
}
impl CursorNode {
    fn new(node: Node) -> Self {
        Self {
            layer: NativeCursorLayer {
                node: node.clone(),
                area: NativeCursorArea {
                    node: node.clone(),
                    kind: NativeCursorAreaKind::Enclosing,
                },
            },
            area: NativeCursorArea {
                node: node.clone(),
                kind: NativeCursorAreaKind::Own,
            },
            view_area: NativeCursorArea {
                node: node.clone(),
                kind: NativeCursorAreaKind::View,
            },
            node,
        }
    }
}
impl source_cursor::CursorNode for CursorNode {
    fn IsLink(&self) -> bool {
        // Node::IsLink is a Node member; it is read for every node kind.
        self.node
            .Read(|document, index| document.IsLinkForEditing(index))
            .unwrap_or(false)
    }
    fn AsHTMLInputElement(&self) -> Option<&dyn source_cursor::CursorInputElement> {
        self.node.IsHTMLElement("input").then_some(self as _)
    }
    fn IsEditable(&self) -> bool {
        self.node.IsEditable()
    }
    fn IsTextNode(&self) -> bool {
        self.node.IsTextNode()
    }
    // Source node.cc:2038-2063: a locked ancestor forces the style and
    // layout-tree update before the selection policy is read again.
    fn CanStartSelection(&self) -> bool {
        node_hit_test::CanStartSelection(&self.node).unwrap_or_else(|_| {
            let element = if self.node.IsElementNode() {
                Some(self.node.clone())
            } else {
                self.node
                    .FlatTreeParentElement()
                    .map(|parent| Node::clone(&parent))
            };
            if let Some(element) = element {
                self.node
                    .Context()
                    .editing
                    .as_ref()
                    .expect("resident selection lifecycle")
                    .UpdateSelectionStyleTree(element.DOMNodeId().expect("live element"));
            }
            node_hit_test::CanStartSelectionAfterLayoutTreeUpdate(&self.node)
        })
    }
    fn IsHTMLAreaElement(&self) -> bool {
        self.node.IsHTMLElement("area")
    }
    fn GetLayoutObject(&self) -> Option<&dyn source_cursor::CursorLayoutObject> {
        self.node.GetLayoutObject().map(|_| self as _)
    }
    fn GetComputedStyle(&self) -> Option<&dyn source_cursor::CursorComputedStyle> {
        self.node.WithStyle(|_| ()).map(|_| self as _)
    }
    fn ImageElement(&self) -> Option<Rc<dyn source_cursor::CursorNode>> {
        let image = self.node.Element()?.ImageElement()?;
        Some(Rc::new(Self::new(Node::clone(&image))) as Rc<dyn source_cursor::CursorNode>)
    }
}
impl source_cursor::CursorInputElement for CursorNode {
    fn FormControlType(&self) -> source_cursor::CursorFormControlType {
        if self
            .node
            .FastGetAttribute("type")
            .is_some_and(|kind| kind.eq_ignore_ascii_case("image"))
        {
            source_cursor::CursorFormControlType::kInputImage
        } else {
            source_cursor::CursorFormControlType::kOther
        }
    }
}
impl source_cursor::CursorLayoutObject for CursorNode {
    fn EnclosingLayer(&self) -> &dyn source_cursor::CursorPaintLayer {
        &self.layer
    }
    fn GetScrollableArea(&self) -> Option<&dyn source_cursor::CursorScrollableArea> {
        self.area.Native().map(|_| &self.area as _)
    }
    fn IsDocumentElement(&self) -> bool {
        self.node
            .GetLayoutObject()
            .is_some_and(|object| object.IsDocumentElement())
    }
    fn ViewScrollableArea(&self) -> Option<&dyn source_cursor::CursorScrollableArea> {
        self.view_area.Native().map(|_| &self.view_area as _)
    }
    fn GetCursor(&self, point: source_cursor::PointF) -> source_cursor::CursorDirective {
        use layout::views::hit_test::CursorDirective as Native;
        match self
            .node
            .GetLayoutObject()
            .expect("native cursor LayoutObject")
            .CursorForLocalPoint(gfx::PointF::new(point.x, point.y))
        {
            Native::kSetCursorBasedOnStyle => {
                source_cursor::CursorDirective::kSetCursorBasedOnStyle
            }
            Native::kDoNotSetCursor => source_cursor::CursorDirective::kDoNotSetCursor,
            Native::kSetCursor => {
                self.node
                    .Diagnostics()
                    .Gap(ResidentCursorCapability::CursorImage);
                source_cursor::CursorDirective::kDoNotSetCursor
            }
        }
    }
    fn StyleRef(&self) -> &dyn source_cursor::CursorComputedStyle {
        self
    }
}

trait NativeCursorStyleAccess {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T>;
    fn ImageGap(&self) -> CursorGap;
}
impl NativeCursorStyleAccess for CursorNode {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        self.node.WithStyle(read)
    }
    fn ImageGap(&self) -> CursorGap {
        self.node.Context().diagnostics.clone()
    }
}
impl NativeCursorStyleAccess for NativeCursorLayer {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        self.Box().map(|box_| read(box_.StyleRef()))
    }
    fn ImageGap(&self) -> CursorGap {
        self.node.Context().diagnostics.clone()
    }
}
// Source event_handler.cc:215-252; custom_scrollbar.cc:426-449. Each
// style read borrows the canonical part style; no cursor list is copied.
struct ResidentCursorScrollbar {
    owner: Persistent<layout::scroll::Scrollbar>,
    part: Cell<u32>,
    gap: CursorGap,
}
impl ResidentCursorScrollbar {
    fn Native(&self) -> &layout::scroll::Scrollbar {
        unsafe { &*self.owner.Get() }
    }
}
impl source_cursor::CursorScrollbar for ResidentCursorScrollbar {
    fn IsCustomScrollbar(&self) -> bool {
        self.Native().IsCustomScrollbar()
    }
    fn HoveredPart(&self) -> u32 {
        self.Native().HoveredPart() as u32
    }
    fn GetScrollbarPartStyleForCursor(
        &self,
        part: u32,
    ) -> Option<&dyn source_cursor::CursorComputedStyle> {
        self.Native().GetScrollbarPartStyleForCursor(part)?;
        self.part.set(part);
        Some(self)
    }
}
impl NativeCursorStyleAccess for ResidentCursorScrollbar {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        self.Native()
            .GetScrollbarPartStyleForCursor(self.part.get())
            .map(read)
    }
    fn ImageGap(&self) -> CursorGap {
        self.gap.clone()
    }
}
impl NativeCursorStyleAccess for NativeCursorArea {
    fn WithCompiledStyle<T>(&self, read: impl FnOnce(&ComputedStyle) -> T) -> Option<T> {
        self.Native()?.ScrollCornerStyle().map(read)
    }
    fn ImageGap(&self) -> CursorGap {
        self.node.Context().diagnostics.clone()
    }
}
fn SourceCursor(style: &ComputedStyle) -> source_cursor::ECursor {
    SourceCursorValue(style.Cursor())
}
fn SourceCursorValue(cursor: StyleCursor) -> source_cursor::ECursor {
    use source_cursor::ECursor as Cursor;
    match cursor {
        StyleCursor::kAuto => Cursor::kAuto,
        StyleCursor::kDefault => Cursor::kDefault,
        StyleCursor::kNone => Cursor::kNone,
        StyleCursor::kContextMenu => Cursor::kContextMenu,
        StyleCursor::kHelp => Cursor::kHelp,
        StyleCursor::kPointer => Cursor::kPointer,
        StyleCursor::kProgress => Cursor::kProgress,
        StyleCursor::kWait => Cursor::kWait,
        StyleCursor::kCell => Cursor::kCell,
        StyleCursor::kCrosshair => Cursor::kCrosshair,
        StyleCursor::kText => Cursor::kText,
        StyleCursor::kVerticalText => Cursor::kVerticalText,
        StyleCursor::kAlias => Cursor::kAlias,
        StyleCursor::kCopy => Cursor::kCopy,
        StyleCursor::kMove => Cursor::kMove,
        StyleCursor::kNoDrop => Cursor::kNoDrop,
        StyleCursor::kNotAllowed => Cursor::kNotAllowed,
        StyleCursor::kEResize => Cursor::kEResize,
        StyleCursor::kNResize => Cursor::kNResize,
        StyleCursor::kNeResize => Cursor::kNeResize,
        StyleCursor::kNwResize => Cursor::kNwResize,
        StyleCursor::kSResize => Cursor::kSResize,
        StyleCursor::kSeResize => Cursor::kSeResize,
        StyleCursor::kSwResize => Cursor::kSwResize,
        StyleCursor::kWResize => Cursor::kWResize,
        StyleCursor::kEwResize => Cursor::kEwResize,
        StyleCursor::kNsResize => Cursor::kNsResize,
        StyleCursor::kNeswResize => Cursor::kNeswResize,
        StyleCursor::kNwseResize => Cursor::kNwseResize,
        StyleCursor::kColResize => Cursor::kColResize,
        StyleCursor::kRowResize => Cursor::kRowResize,
        StyleCursor::kAllScroll => Cursor::kAllScroll,
        StyleCursor::kZoomIn => Cursor::kZoomIn,
        StyleCursor::kZoomOut => Cursor::kZoomOut,
        StyleCursor::kGrab => Cursor::kGrab,
        StyleCursor::kGrabbing => Cursor::kGrabbing,
    }
}
impl<T: NativeCursorStyleAccess> source_cursor::CursorComputedStyle for T {
    fn Cursors(
        &self,
    ) -> Option<Box<dyn Iterator<Item = Box<dyn source_cursor::CursorData + '_>> + '_>> {
        let cursors = self.WithCompiledStyle(|style| style.Cursors())?;
        // The canonical list is retained by the native ComputedStyle owner
        // borrowed for this synchronous query. No style/layout update occurs
        // while EventHandler iterates the list; each projection borrows the
        // original CursorData and only records missing capabilities if visited.
        let cursors = unsafe { cursors.as_ref() }?;
        let gap = self.ImageGap();
        Some(Box::new(cursors.iter().map(move |cursor| {
            Box::new(super::cursor_image::CursorDataProjection::new(
                cursor,
                gap.clone(),
            )) as Box<dyn source_cursor::CursorData>
        })))
    }
    fn Cursor(&self) -> source_cursor::ECursor {
        self.WithCompiledStyle(SourceCursor)
            .unwrap_or(source_cursor::ECursor::kAuto)
    }
    fn IsHorizontalWritingMode(&self) -> bool {
        self.WithCompiledStyle(|style| style.IsHorizontalWritingMode())
            .unwrap_or(true)
    }
    fn UsedResize(&self) -> source_cursor::EResize {
        use foundation::EResize as Native;
        self.WithCompiledStyle(|style| match style.UsedResize() {
            Native::kNone => source_cursor::EResize::kNone,
            Native::kBoth => source_cursor::EResize::kBoth,
            Native::kHorizontal => source_cursor::EResize::kHorizontal,
            Native::kVertical => source_cursor::EResize::kVertical,
            Native::kBlock => source_cursor::EResize::kBlock,
            Native::kInline => source_cursor::EResize::kInline,
        })
        .unwrap_or(source_cursor::EResize::kNone)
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

/// The HitTestResult facts SelectCursor reads, over the result's own nodes.
pub struct ResidentDOMCursorResult {
    scrollbar: Option<ResidentCursorScrollbar>,
    node: Option<CursorNode>,
    local: foundation::PhysicalOffset,
    over_link: bool,
    over_corner: bool,
}
impl source_cursor::CursorHitTestResult for ResidentDOMCursorResult {
    fn InnerPossiblyPseudoNode(&self) -> Option<&dyn source_cursor::CursorNode> {
        self.node.as_ref().map(|node| node as _)
    }
    fn GetScrollbar(&self) -> Option<&dyn source_cursor::CursorScrollbar> {
        self.scrollbar.as_ref().map(|bar| bar as _)
    }
    fn IsOverScrollCorner(&self) -> bool {
        self.over_corner
    }
    fn IsOverLink(&self) -> bool {
        self.over_link
    }
    fn LocalPoint(&self) -> source_cursor::PointF {
        source_cursor::PointF {
            x: self.local.left.ToFloat(),
            y: self.local.top.ToFloat(),
        }
    }
}
impl ResidentDOMCursorResult {
    /// The result's nodes, read under `context` (a cursor query's own
    /// diagnostics) or under the hit test's when None.
    fn ForResult(
        result: &ResidentCursorHitResult,
        context: Option<&Rc<NodeContext>>,
    ) -> Result<(Self, CursorGap), ResidentCursorError> {
        let node = result.InnerPossiblyPseudoNode().map(|node| match context {
            Some(context) => node.WithContext(context.clone()),
            None => Node::clone(node),
        });
        let gap = match (context, node.as_ref()) {
            (Some(context), _) => context.diagnostics.clone(),
            (None, Some(node)) => node.Context().diagnostics.clone(),
            (None, None) => Rc::new(HitTestDiagnostics::default()),
        };
        let scrollbar = result
            .GetScrollbar()
            .map(|bar| ResidentCursorScrollbar {
                owner: bar.Owner().clone(),
                part: Cell::new(0),
                gap: gap.clone(),
            });
        Ok((
            Self {
                scrollbar,
                node: node.map(CursorNode::new),
                local: *result.LocalPoint(),
                over_link: result.IsOverLink(),
                over_corner: result.IsOverScrollCorner(),
            },
            gap,
        ))
    }
}

/// ChromeClient::GetScreenInfo/GetScreenInfos values. The embedding supplies
/// the native cursor size in DIP; it is independent of CSS and Layout geometry.
/// Source event_handler.cc:668-687; render_widget_host_view_base.cc:526-530,948.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ResidentCursorHostMetrics {
    pub device_scale_factor: f32,
    pub system_cursor_size_dip: source_cursor::SizeF,
}
/// The Page facts cursor selection reads: ChromeClient screen info and the
/// preferred color scheme StyleEngine::ResolveColorSchemeForEmbedding uses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CursorScreenInfo {
    pub host_metrics: ResidentCursorHostMetrics,
    pub preferred_color_scheme: source_cursor::ColorScheme,
}

/// ScrollManager already implements CursorScrollManager by reading its actual
/// resize-area and frame AutoscrollController owners. Borrow that manager
/// directly; no compatibility boolean or replacement scroll state is accepted.
pub type ResidentCursorScrollOwner = interaction_scrolling::core::input::scroll_manager::ScrollManager;

/// Hit traversal borrows canonical resident owners. Lifecycle must be clean
/// before traversal; the returned hit drops every loan before cursor policy.
pub struct PreparedResidentCursorQuery<'a> {
    pub layout: LayoutOutput<'a>,
    pub fragments: PaintFragmentCursor<'a>,
    pub paint: &'a paint::PaintEngine,
    pub paths: &'a dyn paint::path_hit_test::PaintPathHitTestFactory,
    pub lifecycle_clean: bool,
    pub child_frames: &'a dyn PreparedLocalChildFrameQueries,
    pub native_paths: std::sync::Arc<dyn foundation::native_path::NativePathFactory>,
    pub editing_positions:
        Rc<dyn interaction_editing::core::editing::editing_position_context::resident_editing_positions::ResidentEditingPositionQueries>,
}

/// The LocalFrame facts cursor policy reads, each answered by the frame's
/// editing owner for that one query.
struct CursorPolicyFrame<'a> {
    queries: &'a dyn interaction_editing::core::editing::editing_position_context::resident_editing_positions::ResidentEditingPositionQueries,
    screen: CursorScreenInfo,
}
impl source_cursor::CursorPolicyFrame for CursorPolicyFrame<'_> {
    fn Page(&self) -> Option<&dyn source_cursor::CursorPage> {
        Some(self)
    }
    fn UpdateStyleAndLayout(&self, _: source_cursor::CursorDocumentUpdateReason) {
        self.queries.UpdateCursorStyleAndLayout();
    }
    fn HTMLAreaElementDisplayNoneEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::HTMLAreaElementDisplayNoneEnabled()
    }
    fn ResolveColorSchemeForEmbedding(
        &self,
        style: &dyn source_cursor::CursorComputedStyle,
    ) -> source_cursor::ColorScheme {
        // Source StyleEngine::ResolveColorSchemeForEmbedding, cc:4659-4671.
        if style.ColorSchemeFlagsIsNormal() {
            self.screen.preferred_color_scheme
        } else if style.DarkColorScheme() {
            source_cursor::ColorScheme::kDark
        } else {
            source_cursor::ColorScheme::kLight
        }
    }
    fn VisibleSelectionInDomTreeIsNone(&self) -> bool {
        self.queries.VisibleSelectionInDomTreeIsNone()
    }
    fn ContentLocalToRootAncestorPoint(
        &self,
        point: source_cursor::PointF,
    ) -> source_cursor::PointF {
        let point = self
            .queries
            .ContentLocalToRootAncestorPoint(gfx::PointF::new(point.x, point.y));
        source_cursor::PointF {
            x: point.x(),
            y: point.y(),
        }
    }
    fn MapContentRectToVisualRectInRootAncestorSpace(
        &self,
        rect: source_cursor::Rect,
    ) -> source_cursor::Rect {
        let rect = self.queries.MapContentRectToRootAncestorSpace(gfx::RectF::new(
            gfx::PointF::new(rect.origin.x, rect.origin.y),
            gfx::SizeF::new(rect.size.width, rect.size.height),
        ));
        RectValue(rect)
    }
}
fn RectValue(rect: gfx::RectF) -> source_cursor::Rect {
    source_cursor::Rect {
        origin: source_cursor::PointF {
            x: rect.x(),
            y: rect.y(),
        },
        size: source_cursor::SizeF {
            width: rect.width(),
            height: rect.height(),
        },
    }
}
impl source_cursor::CursorPage for CursorPolicyFrame<'_> {
    fn DeviceScaleFactor(&self, _: &dyn source_cursor::CursorPolicyFrame) -> f32 {
        self.screen.host_metrics.device_scale_factor
    }
    fn SystemCursorSize(&self, _: &dyn source_cursor::CursorPolicyFrame) -> source_cursor::SizeF {
        self.screen.host_metrics.system_cursor_size_dip
    }
    fn VisibleContentRectExcludingScrollbars(&self) -> source_cursor::Rect {
        RectValue(self.queries.VisibleContentRectExcludingScrollbars())
    }
}

/// The root frame of a resident query has no VisualViewport area, matching
/// the PageScrollFrameState its ScrollManager uses.
struct RootFrameViewport;
impl interaction_hit_testing::resident::query_services::ResidentQueryViewport
    for RootFrameViewport
{
    fn RootFrameToVisualViewport(&self, point: gfx::Point) -> gfx::Point {
        point
    }
}

fn CSSPoint(
    fragments: PaintFragmentCursor<'_>,
    point: layout::input::Offset,
) -> foundation::PhysicalOffset {
    let zoom = fragments
        .DocumentResources()
        .map_or(1.0, |resources| resources.layout_zoom_factor)
        .max(f64::MIN_POSITIVE);
    foundation::PhysicalOffset::new(
        foundation::LayoutUnit::FromDoubleRound(point.x * zoom),
        foundation::LayoutUnit::FromDoubleRound(point.y * zoom),
    )
}

/// LayoutView::HitTest from the root PaintLayer of a prepared resident
/// query (paint_layer.cc:1039-1094), with EventHandler's read-only request
/// (event_handler.cc:525-535).
fn HitTestPreparedResident(
    document: &crate::ownership::InteractionDocument,
    point: layout::input::Offset,
    query: &PreparedResidentCursorQuery<'_>,
    extra_flags: u32,
) -> Result<(ResidentCursorHitResult, CursorGap), ResidentCursorError> {
    use foundation::{PhysicalOffset, PhysicalRect};
    use interaction_hit_testing::core::{
        layout::{
            hit_test_location::HitTestLocation,
            hit_test_request::RequestType,
            hit_test_result::{HitTestResult, HitTestResultRequest},
        },
        paint::paint_layer_hit_test,
    };
    if !query.lifecycle_clean {
        return Err(ResidentCursorError::PrePaintNotReady);
    }
    let nodes = ResidentDOMNodes::new(
        document.clone(),
        query.layout,
        query.fragments,
        query.child_frames,
        query.editing_positions.clone(),
        query.native_paths.clone(),
    );
    // Borrow and prepare the canonical source stacking owner once. All layer
    // descendants must come from this same retained Paint domain.
    let order = query
        .paint
        .ResidentLayerOrder(
            query.fragments,
            paint::resident_hit_test::ResidentLayerSelection {
                negative_z: true,
                normal_flow: true,
                positive_z: true,
            },
            true,
        )
        .ok_or(ResidentCursorError::PrePaintNotReady)?;
    drop(order);
    let paint_root = query
        .paint
        .ResidentHitTest(query.fragments)
        .ok_or(ResidentCursorError::PrePaintNotReady)?;
    let services = interaction_hit_testing::resident::query_services::ResidentQueryServices::new(
        query.paint,
        query.fragments,
        &nodes,
        &RootFrameViewport,
        query.paths,
    );
    let layer = interaction_hit_testing::resident::ResidentLayer::new(
        query.paint,
        query.fragments,
        query.fragments,
        &services,
    )
    .ok_or(ResidentCursorError::PrePaintNotReady)?;
    if layer.resident.Identity() != paint_root.Identity() {
        return Err(ResidentCursorError::LayerIdentityMismatch);
    }
    let location = HitTestLocation::FromPhysicalOffset(CSSPoint(query.fragments, point));
    // Source: event_handler.cc:525-535 (read-only cursor query),
    // paint_layer.cc:1039-1094, event_handler.cc:573-854 (selection).
    let request = HitTestResultRequest::<()>::new(
        RequestType::kReadOnly as u32 | RequestType::kAllowChildFrameContent as u32 | extra_flags,
        None,
        None,
    );
    let mut result = HitTestResult::new(&request, &location);
    let area = PhysicalRect::new(PhysicalOffset::default(), query.fragments.Cursor().Size());
    paint_layer_hit_test::HitTest(&layer, &location, &mut result, &area);
    if let Some(error) = interaction_hit_testing::resident::ResidentLayerServices::QueryError(&services) {
        return Err(ResidentCursorError::HitTest(error));
    }
    nodes.CheckQuery().map_err(ResidentCursorError::Unsupported)?;
    Ok((result, nodes.Diagnostics().clone()))
}

/// Owned hit facts retain only canonical DOM/native identities and source local
/// hit coordinates. No LayoutOutput, Paint borrow or fragment directory survives.
pub struct PreparedResidentCursorHit {
    result: ResidentDOMCursorResult,
    location: ResidentCursorLocation,
    gap: CursorGap,
    editing: Rc<dyn interaction_editing::core::editing::editing_position_context::resident_editing_positions::ResidentEditingPositionQueries>,
}
/// EventHandler::SelectCursor's hit test for a cursor update at `point`.
pub fn PrepareResidentCursor(
    document: &crate::ownership::InteractionDocument,
    point: layout::input::Offset,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<PreparedResidentCursorHit, ResidentCursorError> {
    let (result, _) = HitTestPreparedResident(document, point, &query, 0)?;
    let (result, gap) = ResidentDOMCursorResult::ForResult(&result, None)?;
    Ok(PreparedResidentCursorHit {
        result,
        location: ResidentCursorLocation(CSSPoint(query.fragments, point)),
        gap,
        editing: query.editing_positions.clone(),
    })
}
/// Source event_handler.cc:573-854 runs after the hit-test loans are released.
/// The frame's editing owner borrows resident frame geometry per query.
pub fn SelectPreparedResidentCursor(
    interaction: &crate::adapter::interaction::Interaction<'_>,
    hit: PreparedResidentCursorHit,
    scroll: &ResidentCursorScrollOwner,
    screen: CursorScreenInfo,
    image_failures: &mut Vec<ResidentCursorImageFailure>,
) -> Result<Option<crate::cursor::Cursor>, ResidentCursorError> {
    let frame = CursorPolicyFrame {
        queries: hit.editing.as_ref(),
        screen,
    };
    let owners = interaction.SourceInputOwners();
    let selected = owners
        .CursorPolicy(&frame, scroll, owners.event_handler.as_ref())
        .SelectCursor(&hit.location, &hit.result);
    image_failures.extend(hit.gap.TakeImageFailures());
    hit.gap
        .Check()
        .map(|()| selected)
        .map_err(ResidentCursorError::Unsupported)
}

/// EventHandler already owns the canonical hit. Project that same result into
/// its existing cursor policy without hit testing again or borrowing Layout.
/// The frame's own ScrollManager answers the resize/autoscroll branches.
pub fn SelectEventHandlerCursor(
    interaction: &crate::adapter::interaction::Interaction<'_>,
    location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
    result: &ResidentCursorHitResult,
    screen: CursorScreenInfo,
    image_failures: &mut Vec<ResidentCursorImageFailure>,
) -> Result<Option<crate::cursor::Cursor>, ResidentCursorError> {
    let hit = PrepareEventHandlerCursor(location, result)?;
    let scroll = interaction
        .units
        .scrolling
        .native_scroll
        .borrow()
        .clone()
        .ok_or(ResidentCursorError::MissingScrollOwner)?;
    SelectPreparedResidentCursor(
        interaction,
        hit,
        &scroll.ScrollManager(),
        screen,
        image_failures,
    )
}
fn PrepareEventHandlerCursor(
    location: &interaction_hit_testing::core::layout::hit_test_location::HitTestLocation,
    result: &ResidentCursorHitResult,
) -> Result<PreparedResidentCursorHit, ResidentCursorError> {
    let inner = result
        .InnerPossiblyPseudoNode()
        .ok_or(ResidentCursorError::Unsupported(
            ResidentCursorCapability::DetachedNode,
        ))?;
    let editing = inner
        .Context()
        .editing
        .clone()
        .ok_or(ResidentCursorError::Unsupported(
            ResidentCursorCapability::EditingPositionOwner,
        ))?;
    // A fresh diagnostics scope: this cursor query reports only its own gaps.
    let context = NodeContext::new(Some(editing.clone()), inner.Context().native_paths.clone());
    let (result, gap) = ResidentDOMCursorResult::ForResult(result, Some(&context))?;
    Ok(PreparedResidentCursorHit {
        result,
        location: ResidentCursorLocation(*location.Point()),
        gap,
        editing,
    })
}

/// WebFrameWidgetImpl::GetScrollableContainerIdAt uses the same read-only
/// PaintLayer hit result as other widget point queries, then the source live
/// ScrollableAreaTraversal. No alternate fragment walk or scroll tree exists.
pub fn QueryPreparedResidentScrollContainer(
    document: &crate::ownership::InteractionDocument,
    point: layout::input::Offset,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<Option<foundation::CompositorElementId>, ResidentCursorError> {
    let (result, _) = HitTestPreparedResident(document, point, &query, 0)?;
    let target = result.InnerNode().and_then(|node| node.DOMNodeId());
    let selected = target.and_then(|id| {
        query
            .layout
            .WheelScrollableAreaTraversal(id)
            .next()
            .map(|area| area.GetScrollElementId())
    });
    if std::env::var_os("RECHROM_DIAG_INPUT_HIT_TEST").is_some() {
        eprintln!(
            "interaction-scroll-query point=({}, {}) target={target:?} selected={selected:?}",
            point.x, point.y,
        );
    }
    Ok(selected)
}

/// WebFrameWidgetImpl::ComputeBlockBound, cc:616-651. Uses the same source
/// read-only layer query; DOM supplies its live LayoutTreeBuilder parent and
/// Layout supplies the original object's inline classification and bounds.
pub fn QueryPreparedResidentBlockBounds(
    document: &crate::ownership::InteractionDocument,
    point: layout::input::Offset,
    query: PreparedResidentCursorQuery<'_>,
) -> Result<gfx::Rect, ResidentCursorError> {
    let (mut result, _) = HitTestPreparedResident(
        document,
        point,
        &query,
        interaction_hit_testing::core::layout::hit_test_request::RequestType::kActive as u32,
    )?;
    result.SetToShadowHostIfInUAShadowRoot();
    let mut node = result
        .InnerNodeOrImageMapImage()
        .and_then(|node| node.DOMNodeId());
    drop(result);
    let owner = document.borrow();
    let tree = owner.GetDocument();
    while let Some(id) = node {
        if let Some((is_inline, bounds)) = query.layout.BlockZoomBoundsForNode(id) {
            if !is_inline {
                return Ok(bounds);
            }
        }
        node = tree
            .FindNodeById(id)
            .and_then(|index| tree.LayoutTreeBuilderParent(index))
            .map(|index| tree.Node(index).Id());
    }
    Ok(gfx::Rect::default())
}

// Production facade assembly and a future full EventHandler borrow this exact
// source-state Rc. It is not inferred from pointer capture, hover, or pressed
// compatibility state.
impl source_cursor::CursorEventHandlerState
    for crate::core::input::event_handler::EventHandlerCursorState
{
    fn HasCapturingMouseEventsElement(&self) -> bool {
        crate::core::input::event_handler::EventHandlerCursorState::HasCapturingMouseEventsElement(
            self,
        )
    }
    fn cursor_accessibility_scale_factor(&self) -> f32 {
        crate::core::input::event_handler::EventHandlerCursorState::CursorAccessibilityScaleFactor(
            self,
        )
    }
}
