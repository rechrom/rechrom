/*
 * Copyright (C) 2006, 2007, 2008, 2009, 2010, 2011 Apple Inc. All rights
 * reserved.
 * Copyright (C) 2006 Alexey Proskuryakov (ap@webkit.org)
 * Copyright (C) 2012 Digia Plc. and/or its subsidiary(-ies)
 *
 * Redistribution and use in source and binary forms, with or without
 * modification, are permitted provided that the following conditions
 * are met:
 * 1. Redistributions of source code must retain the above copyright
 *    notice, this list of conditions and the following disclaimer.
 * 2. Redistributions in binary form must reproduce the above copyright
 *    notice, this list of conditions and the following disclaimer in the
 *    documentation and/or other materials provided with the distribution.
 *
 * THIS SOFTWARE IS PROVIDED BY APPLE COMPUTER, INC. ``AS IS'' AND ANY
 * EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
 * IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR
 * PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL APPLE COMPUTER, INC. OR
 * CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL,
 * EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO,
 * PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR
 * PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY
 * OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
 * (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
 * OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
 */
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: third_party/blink/renderer/core/input/event_handler.h:251,292-299,340-347,350,465
// Source: third_party/blink/renderer/core/input/event_handler.cc:174-192,215-252,260-263,485-854
// Cursor-only slice of EventHandler. The main manager retains its original
// frame, selection, mouse, scroll and capture owners; this facade borrows them
// for one synchronous call. No copied hit-test/layout/style tree is retained.
// Dependencies below project only source facts or source operations owned by
// the corresponding DOM, Layout, image and platform objects. Cursor choice,
// scrollbar/area precedence, resize, image rejection and fallback stay here.

#![allow(non_snake_case, non_camel_case_types)]

use interaction_hit_testing::{
    core::{
        dom::node::{ResidentCursorCapability, ResidentCursorImageFailure},
        layout::hit_test_location::HitTestLocation,
    },
    prepared::{PointerHitResult, ResidentCursorError},
    resident::editing_positions::ResidentEditingPositionQueries,
};
use interaction_output::core::input::cursor_values::CursorScreenInfo;
use interaction_scrolling::core::input::scroll_manager::ScrollManager;
use std::{fmt, rc::Rc, sync::Arc};

// Source: ui/gfx/geometry/{point,point_f,size,size_f,rect_f}.h (value ports).
// Small coordinate values cross the boundary; resident geometry does not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PointF {
    pub x: f32,
    pub y: f32,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Size {
    pub width: i32,
    pub height: i32,
}
// gfx::SizeF and the ColorScheme the cursor reads: Page facts every frame's
// view lends (PageViewState), defined in the output leaf.
pub use interaction_output::core::input::cursor_values::{ColorScheme, SizeF};
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub origin: PointF,
    pub size: SizeF,
}
impl Rect {
    fn Contains(&self, other: &Self) -> bool {
        other.origin.x >= self.origin.x
            && other.origin.y >= self.origin.y
            && other.origin.x + other.size.width <= self.origin.x + self.size.width
            && other.origin.y + other.size.height <= self.origin.y + self.size.height
    }
}

// Source: ui/base/cursor/mojom/cursor_type.mojom:10-67.
// Kept source-shaped here until the shared ui cursor value is translated.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(i32)]
pub enum CursorType {
    kNull = -1,
    kPointer,
    kCross,
    kHand,
    kIBeam,
    kWait,
    kHelp,
    kEastResize,
    kNorthResize,
    kNorthEastResize,
    kNorthWestResize,
    kSouthResize,
    kSouthEastResize,
    kSouthWestResize,
    kWestResize,
    kNorthSouthResize,
    kEastWestResize,
    kNorthEastSouthWestResize,
    kNorthWestSouthEastResize,
    kColumnResize,
    kRowResize,
    kMiddlePanning,
    kEastPanning,
    kNorthPanning,
    kNorthEastPanning,
    kNorthWestPanning,
    kSouthPanning,
    kSouthEastPanning,
    kSouthWestPanning,
    kWestPanning,
    kMove,
    kVerticalText,
    kCell,
    kContextMenu,
    kAlias,
    kProgress,
    kNoDrop,
    kCopy,
    kNone,
    kNotAllowed,
    kZoomIn,
    kZoomOut,
    kGrab,
    kGrabbing,
    kMiddlePanningVertical,
    kMiddlePanningHorizontal,
    kCustom,
    kDndNone,
    kDndMove,
    kDndCopy,
    kDndLink,
    kEastWestNoResize,
    kNorthSouthNoResize,
    kNorthEastSouthWestNoResize,
    kNorthWestSouthEastNoResize,
}

// Source: core/css/css_properties.json5:3393-3407,5446-5452. The generated
// ECursor/EResize values are ComputedStyle's, in foundation (no Layout dependency).
use style_values::{ECursor, EResize};

// Source: ui/base/cursor/cursor.h:66-104; cursor.cc:38-61,92-108.
// A bitmap reference retains the existing immutable resource. Pixel reads borrow
// that owner; only the native host copies bytes into a platform cursor.
// Native cursor creation is performed only when the host receives this
// already selected value. The resource's immutable current frame is the cursor
// bitmap (image.cc:396-430, AsSkBitmapForCurrentFrame): unpremultiplied,
// tightly packed RGBA8 pixels in display orientation.
pub type CursorBitmap = image_resource::ImmutableImageBitmap;

pub fn CursorBitmapSize(bitmap: &CursorBitmap) -> Size {
    Size {
        width: bitmap.width as i32,
        height: bitmap.height as i32,
    }
}
#[derive(Clone)]
pub enum Cursor {
    Standard(CursorType),
    Custom {
        bitmap: Arc<CursorBitmap>,
        hot_spot: Point,
        image_scale_factor: f32,
    },
}
impl Default for Cursor {
    fn default() -> Self {
        Self::Standard(CursorType::kPointer)
    }
}
impl PartialEq for Cursor {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Standard(a), Self::Standard(b)) => a == b,
            (
                Self::Custom {
                    bitmap: a,
                    hot_spot: ah,
                    image_scale_factor: ascale,
                },
                Self::Custom {
                    bitmap: b,
                    hot_spot: bh,
                    image_scale_factor: bscale,
                },
            ) => Arc::ptr_eq(a, b) && ah == bh && ascale == bscale,
            _ => false,
        }
    }
}
impl fmt::Debug for Cursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Standard(kind) => f.debug_tuple("Standard").field(kind).finish(),
            Self::Custom {
                bitmap,
                hot_spot,
                image_scale_factor,
            } => f
                .debug_struct("Custom")
                .field("bitmap", &Arc::as_ptr(bitmap))
                .field("size", &CursorBitmapSize(bitmap))
                .field("hot_spot", hot_spot)
                .field("image_scale_factor", image_scale_factor)
                .finish(),
        }
    }
}
impl Cursor {
    pub fn NewCustom(bitmap: Arc<CursorBitmap>, hot_spot: Point, scale: f32) -> Self {
        assert!(scale > 0.0);
        let size = CursorBitmapSize(&bitmap);
        let hot_spot = if size.width > 0 && size.height > 0 {
            Point {
                x: hot_spot.x.clamp(0, size.width - 1),
                y: hot_spot.y.clamp(0, size.height - 1),
            }
        } else {
            Point::default()
        };
        Self::Custom {
            bitmap,
            hot_spot,
            image_scale_factor: scale,
        }
    }

    pub fn AreDimensionsValidForWeb(size: Size, scale_factor: f32) -> bool {
        if scale_factor == 0.0 {
            return false;
        }
        let inverse_scale = 1.0 / scale_factor;
        (size.width as f32 * inverse_scale).ceil() <= 128.0
            && (size.height as f32 * inverse_scale).ceil() <= 128.0
    }
}

// Source: event_handler.cc:215-252,525-757.
// Every reference borrows its canonical owner. GetCursor invokes the existing
// LayoutObject virtual override; it must not implement CSS cursor selection.
//
// The HitTestLocation is its point (HitTestLocation::Point) and the
// LocalFrame/Page facts are the concrete [`CursorPolicyFrame`]. The hit
// result, node, LayoutObject, PaintLayer, ScrollableArea, Scrollbar and
// cursor StyleImage owners are the concrete types of
// event_handler_cursor_owners.rs.
pub use super::event_handler_cursor_owners::{
    CursorData, CursorHitTestResult, CursorImageContent, CursorNode, CursorPaintLayer,
    CursorScrollableArea, CursorScrollbar, CursorStyleImage,
};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorFormControlType {
    kInputImage,
    kOther,
}
pub enum CursorDirective {
    kSetCursorBasedOnStyle,
    kSetCursor(Cursor),
    kDoNotSetCursor,
}
// Kept: the ComputedStyle of four owners (the hit node, the enclosing
// LayoutBox, a custom scrollbar part and the scroll corner), each read
// through its own borrow of the live style.
pub trait CursorComputedStyle {
    fn Cursors(&self) -> Option<Box<dyn Iterator<Item = CursorData<'_>> + '_>>;
    fn Cursor(&self) -> ECursor;
    fn IsHorizontalWritingMode(&self) -> bool;
    fn UsedResize(&self) -> EResize;
    // Source: core/css/style_engine.cc:4659-4671. The frame's StyleEngine
    // resolves embedding color scheme from these native computed facts.
    fn ColorSchemeFlagsIsNormal(&self) -> bool;
    fn DarkColorScheme(&self) -> bool;
}
// Kept: Blink's Image virtual class (BitmapImage, SVGImageForContainer), two
// real impls in the resident cursor projection.
pub trait CursorImage {
    fn IsSVGImage(&self) -> bool;
    fn SizeRespectingOrientation(&self) -> Size;
    fn GetHotSpot(&self) -> Option<Point>;
    fn RectContains(&self, point: Point) -> bool;
    // Image::AsSkBitmapForCurrentFrame can return an empty SkBitmap when
    // its producer cannot supply the current frame (image.cc:399-425).
    // Option preserves that absence without manufacturing drawable pixels.
    fn AsBitmapForCurrentFrameRespectingOrientation(&self) -> Option<Arc<CursorBitmap>>;
    // SVGImageForContainer::Create remains with the document-image owner.
    fn SVGImageForContainer(
        &self,
        size_in_device_pixels: SizeF,
        device_scale_factor: f32,
        color_scheme: ColorScheme,
    ) -> Option<Rc<dyn CursorImage>>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorDocumentUpdateReason {
    kInput,
    kSelection,
}
/// The exact LocalFrame and Page facts consumed by SelectCursor /
/// SelectAutoCursor (event_handler.cc:546-854): the frame's editing owner
/// answers each selection and geometry query, and the Page's ChromeClient
/// screen info (event_handler.cc:668-687) and preferred color scheme are the
/// embedding's values. Keeping this policy frame separate from View/host
/// cursor publication lets a prepared resident query borrow its real owners
/// without fabricating a second EventHandler/View graph.
pub struct CursorPolicyFrame<'a> {
    pub queries: &'a dyn ResidentEditingPositionQueries,
    /// ChromeClient::GetScreenInfo(frame).device_scale_factor.
    pub device_scale_factor: f32,
    /// ChromeClient::GetScreenInfos(frame).system_cursor_size, in DIP.
    pub system_cursor_size_dip: SizeF,
    /// The preferred color scheme StyleEngine::ResolveColorSchemeForEmbedding
    /// uses for a normal color-scheme.
    pub preferred_color_scheme: ColorScheme,
}
impl CursorPolicyFrame<'_> {
    // frame_->GetDocument()->UpdateStyleAndLayout(reason).
    pub fn UpdateStyleAndLayout(&self, _: CursorDocumentUpdateReason) {
        self.queries.UpdateCursorStyleAndLayout();
    }
    pub fn HTMLAreaElementDisplayNoneEnabled(&self) -> bool {
        foundation::RuntimeEnabledFeatures::HTMLAreaElementDisplayNoneEnabled()
    }
    // Source: core/css/style_engine.cc:4659-4671
    // StyleEngine::ResolveColorSchemeForEmbedding.
    pub fn ResolveColorSchemeForEmbedding(&self, style: &dyn CursorComputedStyle) -> ColorScheme {
        if style.ColorSchemeFlagsIsNormal() {
            self.preferred_color_scheme
        } else if style.DarkColorScheme() {
            ColorScheme::kDark
        } else {
            ColorScheme::kLight
        }
    }
    // frame_->Selection().ComputeVisibleSelectionInDOMTree().IsNone().
    pub fn VisibleSelectionInDomTreeIsNone(&self) -> bool {
        self.queries.VisibleSelectionInDomTreeIsNone()
    }
    // frame_->ContentLayoutObject()->LocalToAncestorPoint(point, nullptr).
    pub fn ContentLocalToRootAncestorPoint(&self, point: PointF) -> PointF {
        let point = self
            .queries
            .ContentLocalToRootAncestorPoint(gfx::PointF::new(point.x, point.y));
        PointF {
            x: point.x(),
            y: point.y(),
        }
    }
    // frame_->ContentLayoutObject()->MapToVisualRectInAncestorSpace(nullptr,
    // frame_rect).
    pub fn MapContentRectToVisualRectInRootAncestorSpace(&self, rect: Rect) -> Rect {
        RectValue(
            self.queries
                .MapContentRectToRootAncestorSpace(gfx::RectF::new(
                    gfx::PointF::new(rect.origin.x, rect.origin.y),
                    gfx::SizeF::new(rect.size.width, rect.size.height),
                )),
        )
    }
    // page->GetChromeClient().GetScreenInfo(*frame_).device_scale_factor.
    pub fn DeviceScaleFactor(&self) -> f32 {
        self.device_scale_factor
    }
    // page->GetChromeClient().GetScreenInfos(*frame_).system_cursor_size.
    pub fn SystemCursorSize(&self) -> SizeF {
        self.system_cursor_size_dip
    }
    // frame_->View()->LayoutViewport()->VisibleContentRect(
    // kExcludeScrollbars).
    pub fn VisibleContentRectExcludingScrollbars(&self) -> Rect {
        RectValue(self.queries.VisibleContentRectExcludingScrollbars())
    }
}
fn RectValue(rect: gfx::RectF) -> Rect {
    Rect {
        origin: PointF {
            x: rect.x(),
            y: rect.y(),
        },
        size: SizeF {
            width: rect.width(),
            height: rect.height(),
        },
    }
}

// Source: event_handler.h:292-299,340-347,465.
/// One synchronous EventHandler::SelectCursor call. Only the default
/// implementation needs to resolve CSS cursor images and editing queries.
pub struct CursorInput<'a> {
    pub location: &'a HitTestLocation,
    pub result: &'a PointerHitResult,
    pub screen: CursorScreenInfo,
    pub scroll_manager: Option<&'a ScrollManager>,
    pub has_mouse_capture: bool,
    pub mouse_pressed: bool,
    pub mouse_down_may_start_select: bool,
    pub mouse_down_may_start_drag: bool,
    pub accessibility_scale_factor: f32,
    pub image_failures: &'a mut Vec<ResidentCursorImageFailure>,
}

/// Ok(None) keeps the widget cursor. A failed query cannot certify a hit.
pub type CursorSelection = Result<Option<Cursor>, ResidentCursorError>;

// Kept: embedders can replace EventHandler::SelectCursor (event_handler.cc:573-844)
// without replacing mouse dispatch, hit testing or the widget cursor sink.
pub trait ICursorEngine: 'static {
    /// Called once at widget assembly. A child may retain either handle
    /// and drop it without disabling synchronous selection for mouse hits.
    fn RegisterCursorUpdates(
        &mut self,
        events: &mut crate::CursorUpdateRegistry,
    ) -> Option<crate::CursorUpdateRegistration> {
        Some(events.Register())
    }

    fn SelectCursor(&self, input: CursorInput<'_>) -> CursorSelection;
}

pub struct CursorEngine;

// Source: event_handler.cc:174-192.
fn DetermineHotSpot(image: &dyn CursorImage, specified: bool, hot_spot: Point) -> Point {
    if specified {
        return hot_spot;
    }
    if let Some(intrinsic) = image.GetHotSpot() {
        if image.RectContains(intrinsic) {
            return intrinsic;
        }
    }
    Point::default()
}

// Source: event_handler.cc:215-252.
fn GetComputedStyleFromScrollbar<'a>(
    layout_object: &'a CursorNode,
    result: &'a CursorHitTestResult,
) -> Option<&'a dyn CursorComputedStyle> {
    if result.IsOverScrollCorner() {
        let mut scrollable_area = layout_object.GetScrollableArea();
        if layout_object.IsDocumentElement() {
            scrollable_area = layout_object.ViewScrollableArea();
        }
        let scrollable_area = scrollable_area?;
        if let Some(style) = scrollable_area.ScrollCornerStyle() {
            return Some(style);
        }
    }
    if let Some(scrollbar) = result.GetScrollbar() {
        if scrollbar.IsCustomScrollbar() {
            if let Some(style) = scrollbar.GetScrollbarPartStyleForCursor(scrollbar.HoveredPart()) {
                return Some(style);
            }
        }
    }
    None
}

// Source: event_handler.cc:260-263.
const MAXIMUM_CURSOR_SIZE_WITHOUT_FALLBACK: f32 = 32.0;

// Source: event_handler.cc:485-489.
fn IsSubmitImage(node: &CursorNode) -> bool {
    node.AsHTMLInputElement()
        .is_some_and(|input| input.FormControlType() == CursorFormControlType::kInputImage)
}

impl CursorEngine {
    // Source: event_handler.h:251; event_handler.cc:491-495.
    pub fn UsesHandCursor(node: Option<&CursorNode>) -> bool {
        node.is_some_and(|node| (node.IsLink() || IsSubmitImage(node)) && !node.IsEditable())
    }

    // Source: event_handler.h:342; event_handler.cc:537-544.
    fn ShouldShowResizeForNode(layout_object: &CursorNode, location: PointF) -> bool {
        let point = location;
        layout_object
            .EnclosingLayer()
            .GetScrollableArea()
            .is_some_and(|area| {
                area.IsAbsolutePointInResizeControlForPointer(Point {
                    x: (point.x + 0.5).floor() as i32,
                    y: (point.y + 0.5).floor() as i32,
                })
            })
    }
    // Source: event_handler.h:340; event_handler.cc:546-560.
    fn IsSelectingLink(input: &CursorInput<'_>, frame: &CursorPolicyFrame<'_>) -> bool {
        frame.UpdateStyleAndLayout(CursorDocumentUpdateReason::kSelection);
        let mouse_selection = !input.has_mouse_capture
            && input.mouse_pressed
            && input.mouse_down_may_start_select
            && !input.mouse_down_may_start_drag
            && !frame.VisibleSelectionInDomTreeIsNone();
        mouse_selection && input.result.IsOverLink()
    }

    // Source: event_handler.h:345-347; event_handler.cc:846-854.
    fn SelectAutoCursor(
        result: &CursorHitTestResult,
        node: Option<&CursorNode>,
        i_beam: CursorType,
    ) -> Option<Cursor> {
        Some(SelectAutoCursorForNode(node, result.IsOverLink(), i_beam))
    }
}

impl ICursorEngine for CursorEngine {
    fn SelectCursor(&self, input: CursorInput<'_>) -> CursorSelection {
        // event_handler.cc:573-587. Leave resize and panning cursors alone
        // before consulting the hit node or its computed style.
        let scroll = input
            .scroll_manager
            .ok_or(ResidentCursorError::MissingScrollOwner)?;
        if scroll.InResizeMode() || scroll.MiddleClickAutoscrollInProgress() {
            return Ok(None);
        }
        // Give this query its own diagnostics. Only the short-lived hit
        // handle changes context. The original hit remains with the caller.
        let owner = input
            .result
            .InnerNodeDocument()
            .ok_or(ResidentCursorError::Unsupported(
                ResidentCursorCapability::DetachedNode,
            ))?;
        let context = owner.WithServices(owner.editing.clone(), owner.native_paths.clone());
        let (result, gap) = CursorHitTestResult::ForResult(input.result, context);
        let frame = CursorPolicyFrame {
            queries: owner
                .editing
                .as_deref()
                .ok_or(ResidentCursorError::Unsupported(
                    ResidentCursorCapability::EditingPositionOwner,
                ))?,
            device_scale_factor: input.screen.host_metrics.device_scale_factor,
            system_cursor_size_dip: input.screen.host_metrics.system_cursor_size_dip,
            preferred_color_scheme: input.screen.preferred_color_scheme,
        };
        let selected = Self::SelectCursorForHit(&input, &frame, &result);
        input.image_failures.extend(gap.TakeImageFailures());
        gap.Check().map_err(ResidentCursorError::Unsupported)?;
        Ok(selected)
    }
}

impl CursorEngine {
    // Source: event_handler.h:343-344; event_handler.cc:588-844.
    fn SelectCursorForHit(
        input: &CursorInput<'_>,
        frame: &CursorPolicyFrame<'_>,
        result: &CursorHitTestResult,
    ) -> Option<Cursor> {
        let point = input.location.Point();
        let location = PointF {
            x: point.left.ToFloat(),
            y: point.top.ToFloat(),
        };
        if result
            .GetScrollbar()
            .is_some_and(|scrollbar| !scrollbar.IsCustomScrollbar())
        {
            return Some(Cursor::Standard(CursorType::kPointer));
        }
        let node = result.InnerPossiblyPseudoNode();
        let Some(hit_node) = node else {
            return Self::SelectAutoCursor(result, node, CursorType::kIBeam);
        };
        let mut hit_layout_object = hit_node.GetLayoutObject();
        let mut area_style = None;
        let area_image;
        if hit_node.IsHTMLAreaElement()
            && hit_layout_object.is_none()
            && frame.HTMLAreaElementDisplayNoneEnabled()
        {
            area_style = hit_node.GetComputedStyle();
            if area_style.is_some() {
                area_image = hit_node.ImageElement();
                hit_layout_object = area_image
                    .as_ref()
                    .and_then(|image| image.GetLayoutObject());
            }
        }
        let Some(layout_object) = hit_layout_object else {
            return Self::SelectAutoCursor(result, node, CursorType::kIBeam);
        };
        if area_style.is_none() && Self::ShouldShowResizeForNode(layout_object, location) {
            let box_ = layout_object.EnclosingLayer().GetLayoutBox();
            return Some(Cursor::Standard(match box_.StyleRef().UsedResize() {
                EResize::kVertical => CursorType::kNorthSouthResize,
                EResize::kHorizontal => CursorType::kEastWestResize,
                EResize::kBoth => {
                    if box_.ShouldPlaceBlockDirectionScrollbarOnLogicalLeft() {
                        CursorType::kSouthWestResize
                    } else {
                        CursorType::kSouthEastResize
                    }
                }
                _ => CursorType::kPointer,
            }));
        }
        match layout_object.GetCursor(result.LocalPoint()) {
            CursorDirective::kSetCursorBasedOnStyle => (),
            CursorDirective::kSetCursor(cursor) => return Some(cursor),
            CursorDirective::kDoNotSetCursor => return None,
        }
        let scrollbar_style = GetComputedStyleFromScrollbar(layout_object, result);
        let style = area_style
            .or(scrollbar_style)
            .unwrap_or_else(|| layout_object.StyleRef());
        if let Some(cursors) = style.Cursors() {
            for cursor in cursors {
                let Some(style_image) = cursor.GetImage().filter(|image| image.CanRender()) else {
                    continue;
                };
                let mut scale = style_image.ImageScaleFactor();
                let mut image = style_image
                    .CachedImage()
                    .expect("renderable cursor has CachedImage")
                    .GetImage();
                let device_scale_factor = frame.DeviceScaleFactor();
                let svg_image_holder;
                if image.IsSVGImage() {
                    scale *= device_scale_factor;
                    let default_size = frame.SystemCursorSize();
                    let Some(size_in_device_pixels) = style_image.ImageSize(
                        device_scale_factor,
                        SizeF {
                            width: default_size.width * device_scale_factor,
                            height: default_size.height * device_scale_factor,
                        },
                    ) else {
                        continue;
                    };
                    let Some(container_image) = image.SVGImageForContainer(
                        size_in_device_pixels,
                        device_scale_factor,
                        frame.ResolveColorSchemeForEmbedding(style),
                    ) else {
                        continue;
                    };
                    svg_image_holder = container_image;
                    image = svg_image_holder.as_ref();
                }
                let size = image.SizeRespectingOrientation();
                if size.width <= 0
                    || size.height <= 0
                    || !Cursor::AreDimensionsValidForWeb(size, scale)
                {
                    continue;
                }
                let specified_hot_spot = cursor.HotSpot();
                let hot_spot = Point {
                    // gfx::ScaleToRoundedPoint uses ClampRound (ties away
                    // from zero), unlike PhysicalOffset's LayoutUnit round.
                    x: (specified_hot_spot.x as f32 * scale).round() as i32,
                    y: (specified_hot_spot.y as f32 * scale).round() as i32,
                };
                let Some(bitmap) = image.AsBitmapForCurrentFrameRespectingOrientation() else {
                    continue;
                };
                let custom_cursor = Cursor::NewCustom(
                    bitmap,
                    DetermineHotSpot(image, cursor.HotSpotSpecified(), hot_spot),
                    scale,
                );
                let Cursor::Custom {
                    bitmap,
                    hot_spot,
                    image_scale_factor,
                } = &custom_cursor
                else {
                    unreachable!()
                };
                let bitmap_size = CursorBitmapSize(bitmap);
                let inverse_scale = 1.0 / image_scale_factor;
                let custom_bitmap_size = SizeF {
                    width: bitmap_size.width as f32 * inverse_scale,
                    height: bitmap_size.height as f32 * inverse_scale,
                };
                if custom_bitmap_size.width > MAXIMUM_CURSOR_SIZE_WITHOUT_FALLBACK
                    || custom_bitmap_size.height > MAXIMUM_CURSOR_SIZE_WITHOUT_FALLBACK
                {
                    let ancestor_location = frame.ContentLocalToRootAncestorPoint(location);
                    let scale_factor = input.accessibility_scale_factor
                        * if image.IsSVGImage() {
                            1.0
                        } else {
                            device_scale_factor
                        };
                    let scaled_hot_spot = PointF {
                        x: hot_spot.x as f32 * (scale_factor / image_scale_factor),
                        y: hot_spot.y as f32 * (scale_factor / image_scale_factor),
                    };
                    let cursor_rect = Rect {
                        origin: PointF {
                            x: ancestor_location.x - scaled_hot_spot.x.floor(),
                            y: ancestor_location.y - scaled_hot_spot.y.floor(),
                        },
                        size: SizeF {
                            width: (custom_bitmap_size.width * scale_factor).floor(),
                            height: (custom_bitmap_size.height * scale_factor).floor(),
                        },
                    };
                    let frame_rect = frame.MapContentRectToVisualRectInRootAncestorSpace(
                        frame.VisibleContentRectExcludingScrollbars(),
                    );
                    if !frame_rect.Contains(&cursor_rect) {
                        continue;
                    }
                }
                return Some(custom_cursor);
            }
        }
        let i_beam = if style.IsHorizontalWritingMode() {
            CursorType::kIBeam
        } else {
            CursorType::kVerticalText
        };
        let cursor = style.Cursor();
        if cursor == ECursor::kAuto {
            return Self::SelectAutoCursor(result, node, i_beam);
        }
        let selecting_link = cursor == ECursor::kPointer && Self::IsSelectingLink(input, frame);
        let selected = SelectStandardCursor(cursor, i_beam, selecting_link)
            .expect("auto cursor was handled by source SelectAutoCursor");
        Some(Cursor::Standard(selected))
    }
}

// Source: event_handler.h:341; event_handler.cc:562-571,846-854.
// These source decisions consume only the hit node/link fact. Both the full
// EventHandler entry and the resident compatibility tail borrow this same
// implementation; no frame, manager state or hit result is fabricated.
pub fn SelectAutoCursorForNode(
    node: Option<&CursorNode>,
    over_link: bool,
    i_beam: CursorType,
) -> Cursor {
    let show_i_beam = node.is_some_and(|node| {
        (node.IsTextNode() && (node.CanStartSelection() || over_link)) || node.IsEditable()
    });
    Cursor::Standard(if show_i_beam {
        i_beam
    } else {
        CursorType::kPointer
    })
}

// Source: event_handler.cc:757-843. Auto policy remains in SelectAutoCursor;
// the style switch is reused by the transitional adapter without duplicating it.
pub fn SelectStandardCursor(
    cursor: ECursor,
    i_beam: CursorType,
    selecting_link: bool,
) -> Option<CursorType> {
    Some(match cursor {
        ECursor::kAuto => return None,
        ECursor::kCrosshair => CursorType::kCross,
        ECursor::kPointer => {
            if selecting_link {
                i_beam
            } else {
                CursorType::kHand
            }
        }
        ECursor::kMove => CursorType::kMove,
        ECursor::kAllScroll => CursorType::kMove,
        ECursor::kEResize => CursorType::kEastResize,
        ECursor::kWResize => CursorType::kWestResize,
        ECursor::kNResize => CursorType::kNorthResize,
        ECursor::kSResize => CursorType::kSouthResize,
        ECursor::kNeResize => CursorType::kNorthEastResize,
        ECursor::kSwResize => CursorType::kSouthWestResize,
        ECursor::kNwResize => CursorType::kNorthWestResize,
        ECursor::kSeResize => CursorType::kSouthEastResize,
        ECursor::kNsResize => CursorType::kNorthSouthResize,
        ECursor::kEwResize => CursorType::kEastWestResize,
        ECursor::kNeswResize => CursorType::kNorthEastSouthWestResize,
        ECursor::kNwseResize => CursorType::kNorthWestSouthEastResize,
        ECursor::kColResize => CursorType::kColumnResize,
        ECursor::kRowResize => CursorType::kRowResize,
        ECursor::kText => i_beam,
        ECursor::kWait => CursorType::kWait,
        ECursor::kHelp => CursorType::kHelp,
        ECursor::kVerticalText => CursorType::kVerticalText,
        ECursor::kCell => CursorType::kCell,
        ECursor::kContextMenu => CursorType::kContextMenu,
        ECursor::kProgress => CursorType::kProgress,
        ECursor::kNoDrop => CursorType::kNoDrop,
        ECursor::kAlias => CursorType::kAlias,
        ECursor::kCopy => CursorType::kCopy,
        ECursor::kNone => CursorType::kNone,
        ECursor::kNotAllowed => CursorType::kNotAllowed,
        ECursor::kDefault => CursorType::kPointer,
        ECursor::kZoomIn => CursorType::kZoomIn,
        ECursor::kZoomOut => CursorType::kZoomOut,
        ECursor::kGrab => CursorType::kGrab,
        ECursor::kGrabbing => CursorType::kGrabbing,
    })
}
