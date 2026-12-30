#![allow(non_snake_case)]

// Painter family: box. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use foundation::StableSort;
use std::cell::RefCell;
#[allow(unused_imports)]
use paint_painter_base::ObjectPaintChunkProperties;
use paint_painter_base::FragmentDisplayItemClientInfo as _;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::background_geometry::{ResolveBackgroundTile, ResolveBackgroundTileSize};
use crate::box_border_painter::{BoxBorderPainter, DrawBoxSide, RoundedBorderSideClips};
use crate::box_decoration_data::BoxDecorationData;
use crate::object_painter::GetHitTestOpaqueness;
use crate::contoured_border_geometry::{
    ExpandCornerRadiiAxes, IncludedBorderEdges, ResolveCornerRadiiForStyle,
};
use crate::display_item_cache_skipper::DisplayItemCacheSkipper;
use crate::display_item_id::{DisplayItemId, DisplayItemIdType};
use crate::drawing_recorder::DrawingRecorder;
use crate::geometry_mapper::{MapRectWithTransforms, MultiplyTransforms, TranslationTransform};
use crate::line_relative_rect::LineRelativeRect;
use crate::nine_piece_image_painter::NinePieceImagePainter;
use crate::fragment_style::{
    FragmentStyle, InvertColorIfNeededForFragment, StyleBoxShadows, StyleIsVisible,
    StyleOutlineStyle, StyleOutlineWidth, StyleResolvedColor, StyleTextShadows,
    StyleVisitedColor,
};
use crate::paint_auto_dark_mode::{
    ApplyMaskLayerImageAutoDarkModeForStyle, ElementRole,
    GetImageAutoDarkModeForStyle,
};
use layout_style_paint::style_paint_values::SvgPaintOrder;
use layout_style_paint::style_paint_values as style_values;
use layout_style_paint::visited_dependent_color::ColorLonghand;
use crate::paint_context::PaintContext;
use crate::paint_engine::{
    DisplayItem, DisplayItemType, PaintHitTestOpaqueness, PaintPhase,
    ResolveDocumentImageContainerKey,
};
use crate::paint_info::PaintInfo;
use crate::paint_property_tree::{
    ClipPaintPropertyNode, EffectPaintPropertyNode, PaintPropertyNodeLifecycle, PropertyTreeState,
};
use crate::paint_shader_resolver::{PrivacyPreservingPaintServer, ResolvePaintShader};
use crate::paint_object::PaintObject;
use prepaint::fragment_data::PrePaintFragmentData;
use crate::scrollable_area_painter::ScrollableAreaPainter;
use crate::selection_bounds_recorder::SelectionBoundsRecorder;
use crate::box_painter_base::{
    BackgroundForPaintingForStyle, BackgroundInsets, BackgroundRadii, DecorationRect,
    DecorationVisualRectFor, FragmentEnclosingRect,
    FragmentPaintOffset, FragmentSelfCullRect, IsVisibleInCullRect,
    ShouldForceWhiteBackgroundForPrintEconomyForStyle, StyleMayHaveCornerRadius,
    TextPaintOriginFor, UsedBackgroundGeometryBox,
};
use crate::text_decoration_pass::{Phase as TextDecorationPhase, TextDecorationPainter};
use paint_painter_base::PainterRegistry;
use crate::PaintRect;
use foundation::{
    blink_geometry::transforms::affine_transform::AffineTransform, LayoutUnit, PhysicalOffset,
    PhysicalRect, PhysicalSize, WritingMode as StyleWritingMode,
};
use layout::result::FragmentKind;
use layout::result::{CanvasBackgroundPaintView, FragmentPaintData};
use paint_input_types::{FragmentPaintRect, PaintGlyph, PaintResources};
use layout::values::{BackgroundBleedAvoidance, BleedAvoidanceIsClipping};
use paint_input_types::CaretShape;
use layout_style::style::computed_style::ComputedStyle;
use layout::values::{Display, FloatSide, FocusedImageMapArea, ImageMapAreaShape, ListStyleType, NodeKind};
use paint_input_types::layout_input::{
    BorderLineStyle, Edges, Offset, PaintImage, PaintPathCommand, PaintPathVerb, Size,
    TransformMatrix, WritingMode,
};
use paint_input_types::layout_input_types::Color;
use paint_input_types::paint_input::{
    BackgroundAttachment, BackgroundBox, BackgroundImageLayer, PaintBlendMode, PaintCornerRadii,
    SvgPaintComponent,
};
use layout::result::SelectionState;
use paint_artifact::geometry_mapper::SourceToDestinationRect;

// Chromium entity: core/paint/box_fragment_painter.h:35-344.
pub struct BoxFragmentPainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    // The painted object's FragmentData (core/paint/fragment_data.h:30-245),
    // resolved once per painter; Chromium's painters read the object's
    // FragmentData directly. None only for fixture nodes without a result
    // state, which keep reading their node-backed PaintObject copies.
    fragment_data: Option<&'n PrePaintFragmentData>,
    context: &'c RefCell<PaintContext<'o>>,
    // The PainterRegistry the box family reaches the other painter families
    // (and the box decoration helpers their decoration rects) through.
    painters: &'o PainterRegistry,
}

/// ToPixelSnappedRect of a local rect built from FragmentPaintOffset.
fn FragmentPixelSnappedRect(
    node: PaintObject<'_, '_>,
    _fragment_data: Option<&PrePaintFragmentData>,
    rect: &PaintRect,
) -> PaintRect {
    node.PixelSnappedRect(rect)
}

/// The pixel-snapped point of a local offset built from FragmentPaintOffset.
fn FragmentPixelSnappedOffset(
    node: PaintObject<'_, '_>,
    _fragment_data: Option<&PrePaintFragmentData>,
    offset: Offset,
) -> Offset {
    node.PixelSnappedOffset(offset)
}

/// FragmentData::ContentsProperties() (fragment_data.h:170-177).
fn FragmentContentsProperties(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> PropertyTreeState {
    match fragment_data {
        Some(data) => data.ContentsProperties(),
        None => node.contents_properties(),
    }
}

/// FragmentData::ContentsTransform() (fragment_data.cc:67-87).
fn FragmentContentsTransform(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> Arc<crate::paint_property_tree::TransformPaintPropertyNode> {
    match fragment_data {
        Some(data) => data.ContentsTransform(),
        None => node.contents_properties().transform,
    }
}

/// The transform of FragmentData::LocalBorderBoxProperties()
/// (fragment_data.h:137-142).
fn FragmentLocalBorderBoxTransform(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> Arc<crate::paint_property_tree::TransformPaintPropertyNode> {
    match fragment_data {
        Some(data) => match data.LocalBorderBoxPropertiesRef() {
            Some(state) => state.transform.clone(),
            None => data.LocalBorderBoxProperties().transform,
        },
        None => node.properties().transform.clone(),
    }
}

/// Whether ObjectPaintProperties holds the TextCombineTransform slot (the
/// node-backed `PaintObject::applies_transform` of a LayoutTextCombine).
fn HasTextCombineTransform(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> bool {
    match fragment_data {
        Some(data) => data
            .PaintProperties()
            .is_some_and(|properties| properties.TextCombineTransform().is_some()),
        None => node.applies_transform(),
    }
}

// Chromium: box_fragment_painter.cc:739-750,817-822. Non-overlay controls
// belong before the scrolling background during a self-background phase;
// every other control path stays in the post-children position.
fn PaintsOverflowControlsBeforeContents(phase: PaintPhase, should_paint_as_overlay: bool) -> bool {
    !should_paint_as_overlay && paint_artifact::paint_phase::ShouldPaintSelfBlockBackground(phase)
}

// Chromium: box_fragment_painter.cc:713-714,795-798. kOutline traverses
// descendants first; kSelfOutlineOnly is the direct layer-root/self pass.
fn PaintsSelfOutlineBeforeChildren(phase: PaintPhase) -> bool {
    phase == PaintPhase::kSelfOutlineOnly
}

fn PaintsSelfOutlineAfterChildren(phase: PaintPhase) -> bool {
    phase == PaintPhase::kOutline
}

// Chromium: box_fragment_painter.cc:100-130.  `hidden` is the exported
// PhysicalFragment/FragmentItem IsHiddenForPaint result and is deliberately
// distinct from CSS visibility. Hidden table parts still supply their
// background to visible cells.
#[cfg(test)]
fn IsVisibleToPaint(fragment: &FragmentPaintData) -> bool {
    !fragment.ViewHidden() && IsVisibleToPaintNotHidden(fragment)
}

/// IsVisibleToPaint for a fragment already known not to be hidden for paint:
/// BoxFragmentPainter::PaintInternal tests IsHiddenForPaint once on entry
/// (box_fragment_painter.cc:643-662) and PaintObject reads only the style
/// visibility after it. Rechrom's paint_walk performs that entry test before
/// it calls the per-phase hooks, so they must not repeat the fragment query.
fn IsVisibleToPaintNotHidden(fragment: &FragmentPaintData) -> bool {
    // box_fragment_painter.cc:100-130: `fragment.Style().Visibility()`.
    StyleIsVisible(FragmentStyle(fragment))
        || matches!(
            fragment.paint.Display(),
            Display::kTableSection
                | Display::kTableHeaderGroup
                | Display::kTableFooterGroup
                | Display::kTableRow
                | Display::kTableColumn
                | Display::kTableColumnGroup
        )
}

// Source: text_painter.cc:669-716. Printing without backgrounds in economy
// mode darkens colors that would disappear against the forced white page.
fn TextColorForWhiteBackground(color: Color) -> Color {
    let byte = |component: f32| (component.clamp(0.0, 1.0) * 255.0).round() as i32;
    let red_from_white = byte(color.red) - 255;
    let green_from_white = byte(color.green) - 255;
    let blue_from_white = byte(color.blue) - 255;
    let difference = red_from_white * red_from_white
        + green_from_white * green_from_white
        + blue_from_white * blue_from_white;
    if difference > 65_025 {
        return color;
    }
    let value = color.red.max(color.green).max(color.blue);
    let multiplier = if value == 0.0 {
        0.0
    } else {
        ((value - 0.33) / value).max(0.0)
    };
    let scale = f32::from_bits(256.0_f32.to_bits() - 1);
    let quantize = |component: f32| (component * multiplier * scale) as i32 as f32 / 255.0;
    Color {
        red: quantize(color.red),
        green: quantize(color.green),
        blue: quantize(color.blue),
        alpha: color.alpha,
    }
}

/// BoxPainterBase::ShouldForceWhiteBackgroundForPrintEconomy(document,
/// fragment.Style()) (box_painter_base.cc).
fn ShouldForceWhiteBackgroundForPrintEconomy(fragment: &FragmentPaintData) -> bool {
    fragment.paint.IsPrinting()
        && FragmentStyle(fragment).PrintColorAdjust() == ::style_values::EPrintColorAdjust::kEconomy
        && !fragment.paint.ShouldPrintBackgrounds()
}

/// LocalFrameView::BaseBackgroundColor and its admission, read from the
/// document's paint resources.
fn BaseBackgroundColor(
    fragment: &FragmentPaintData,
    resources: Option<&PaintResources>,
) -> Option<Color> {
    let resources = resources?;
    if !resources.paints_opaque_base_background {
        return None;
    }
    let color = resources.base_background_color;
    if color.alpha <= 0.0 {
        return None;
    }
    // ViewPainter leaves the printing surface transparent only for the
    // ordinary white paper backdrop. Embedder-provided non-white colors remain
    // observable in print output.
    if fragment.paint.IsPrinting()
        && color.red == 1.0
        && color.green == 1.0
        && color.blue == 1.0
        && color.alpha == 1.0
    {
        return None;
    }
    Some(color)
}

/// ViewPainter::PaintRootElementGroup's `should_clear_canvas`
/// (view_painter.cc:358-361): the document background replaces the canvas
/// only while the view paints its base background; a frame without one (a
/// transparent iframe) blends over what its parent painted.
fn ShouldClearCanvas(fragment: &FragmentPaintData, resources: Option<&PaintResources>) -> bool {
    BaseBackgroundColor(fragment, resources).is_some()
        && resources.is_some_and(|resources| resources.should_clear_document_background)
}

fn CompositeColor(background: Color, foreground: Color) -> Color {
    let foreground_alpha = foreground.alpha.clamp(0.0, 1.0);
    let background_alpha = background.alpha.clamp(0.0, 1.0);
    let alpha = foreground_alpha + background_alpha * (1.0 - foreground_alpha);
    if alpha <= 0.0 {
        return Color::default();
    }
    let background_weight = background_alpha * (1.0 - foreground_alpha);
    Color {
        red: (foreground.red * foreground_alpha + background.red * background_weight) / alpha,
        green: (foreground.green * foreground_alpha + background.green * background_weight) / alpha,
        blue: (foreground.blue * foreground_alpha + background.blue * background_weight) / alpha,
        alpha,
    }
}

fn CanvasBackgroundMarksFirstPaint(
    fragment: &FragmentPaintData,
    resources: Option<&PaintResources>,
    root_color: Color,
) -> bool {
    let Some(document) = resources else {
        return false;
    };
    let painted_base = BaseBackgroundColor(fragment, resources).unwrap_or_default();
    CompositeColor(painted_base, root_color) != document.base_background_color
}

/// document.GetLayoutView()->StyleRef() for a kPageBorderBox (the document
/// background painted on each page), else the fragment's own style. The
/// document element's style is read live through the fragment's View()
/// (box_fragment_painter.cc PaintBoxDecorationBackgroundWithRectImpl reads
/// the LayoutView's StyleRef() for a page border box). A hand-built fixture
/// without a source cursor has no document element to read.
fn BackgroundStyleForPainting<'n>(
    node: PaintObject<'n, '_>,
    fragment: &'n FragmentPaintData,
) -> Option<&'n ComputedStyle> {
    if fragment.IsPageBorderBox() {
        node.SourceCursor()
            .and_then(|cursor| cursor.DocumentElementBackground())
            .map(|root| root.style)
    } else {
        fragment.Style()
    }
}

// Chromium: box_fragment_painter.cc:2009-2014.
fn PaintsTextInPhase(phase: PaintPhase) -> bool {
    matches!(
        phase,
        PaintPhase::kForeground
            | PaintPhase::kSelectionDragImage
            | PaintPhase::kTextClip
            | PaintPhase::kMask
    )
}

fn RefineSelectionStateForTextFragment(
    state: SelectionState,
    fragment_start: u32,
    fragment_end: u32,
    selection_start: Option<u32>,
    selection_end: Option<u32>,
) -> SelectionState {
    let contains = |offset: u32| fragment_start <= offset && offset <= fragment_end;
    match state {
        SelectionState::kStart => selection_start
            .filter(|offset| contains(*offset))
            .map_or(SelectionState::kNone, |_| SelectionState::kStart),
        SelectionState::kEnd => selection_end
            .filter(|offset| contains(*offset))
            .map_or(SelectionState::kNone, |_| SelectionState::kEnd),
        SelectionState::kStartAndEnd => {
            let has_start = selection_start.is_some_and(contains);
            let has_end = selection_end.is_some_and(contains);
            match (has_start, has_end) {
                (true, true) => SelectionState::kStartAndEnd,
                (true, false) => SelectionState::kStart,
                (false, true) => SelectionState::kEnd,
                (false, false) => SelectionState::kInside,
            }
        }
        SelectionState::kInside => SelectionState::kInside,
        _ => SelectionState::kNone,
    }
}

// Chromium: box_fragment_painter.cc:260-321. FragmentItems are projected as
// resident line/inline/text PaintTree nodes. Keep the source pre-order walk
// and split only after two consecutive forced line breaks; atomic inline and
// self-painting-layer contents are not part of the owning formatting context.
fn BuildBackplates(root: PaintObject<'_, '_>) -> Vec<PaintRect> {
    #[derive(Default)]
    struct Backplates {
        paragraphs: Vec<PaintRect>,
        current: Option<PaintRect>,
        consecutive_line_breaks: u32,
    }

    impl Backplates {
        fn AddTextRect(&mut self, rect: PaintRect) {
            if self.consecutive_line_breaks >= 2 {
                if let Some(current) = self.current.take() {
                    self.paragraphs.push(current);
                }
            }
            self.consecutive_line_breaks = 0;
            if let Some(current) = &mut self.current {
                current.union(rect);
            } else {
                self.current = Some(rect);
            }
        }

        fn AddLineBreak(&mut self) {
            self.consecutive_line_breaks += 1;
        }

        fn Finish(mut self) -> Vec<PaintRect> {
            if let Some(current) = self.current.take() {
                self.paragraphs.push(current);
            }
            self.paragraphs
        }
    }

    fn Visit(node: PaintObject<'_, '_>, backplates: &mut Backplates) {
        let Some(fragment) = node.Fragment() else {
            return;
        };
        if node.is_paint_layer() {
            return;
        }
        if !fragment.ViewHidden()
            && matches!(
                fragment.ViewKind(),
                FragmentKind::kText | FragmentKind::kGeneratedText
            )
        {
            if fragment.ViewIsLineBreak() {
                backplates.AddLineBreak();
            } else {
                // Visit stops at PaintLayers, so every item here shares the
                // painter's local property space.
                let paint_offset = FragmentPaintOffset(node, node.FragmentData());
                backplates.AddTextRect(PaintRect {
                    x: paint_offset.x,
                    y: paint_offset.y,
                    width: fragment.ViewSize().width,
                    height: fragment.ViewSize().height,
                });
            }
            return;
        }
        if fragment.ViewPaintedAtomically() {
            return;
        }
        for child in node.Children() {
            let Some(child_fragment) = child.Fragment() else {
                continue;
            };
            if matches!(
                child_fragment.ViewKind(),
                FragmentKind::kLine | FragmentKind::kText | FragmentKind::kGeneratedText
            ) || child_fragment.ViewIsInlineBox()
            {
                Visit(child, backplates);
            }
        }
    }

    let mut backplates = Backplates::default();
    for child in root.Children() {
        Visit(child, &mut backplates);
    }
    backplates.Finish()
}

// cpp: core/paint/box_painter.cc:45-57. Printing and drag-image paint omit
// compositor metadata. Canvas drawElement is the source exception because its
// captured subtree still needs scroll hit testing even without compositing.
fn ShouldRecordScrollHitTestDataForPaint(
    omit_compositing_info: bool,
    canvas_draw_element_enabled: bool,
    is_in_canvas_subtree: bool,
) -> bool {
    !omit_compositing_info || (canvas_draw_element_enabled && is_in_canvas_subtree)
}

// Chromium checks the unsnapped content-box dimensions before pixel snapping,
// then insets the snapped rectangle by half the one-pixel stroke width.
// cpp: core/paint/image_painter.cc:130-135,184-192
fn MissingImagePlaceholderRect(
    is_image: bool,
    content_box: PaintRect,
    mut snapped_content_box: PaintRect,
) -> Option<PaintRect> {
    if !is_image || content_box.width <= 2.0 || content_box.height <= 2.0 {
        return None;
    }
    snapped_content_box.x += 0.5;
    snapped_content_box.y += 0.5;
    snapped_content_box.width -= 1.0;
    snapped_content_box.height -= 1.0;
    (snapped_content_box.width > 0.0 && snapped_content_box.height > 0.0)
        .then_some(snapped_content_box)
}

// Chromium limits sprite-sheet subrect painting to SVG images. Rechrom's
// document-backed PaintImage is the typed SVG image boundary; bitmap images
// deliberately retain the complete visual rect to avoid subrect-decoding
// bleed. FragmentData's cull rect is already in the local paint space.
// cpp: core/paint/image_painter.cc:147-166
fn SvgSpriteVisualRect(
    image: &PaintImage,
    visual_rect: PaintRect,
    local_cull_rect: Option<PaintRect>,
) -> PaintRect {
    if !image.IsDocumentImage() {
        return visual_rect;
    }
    let Some(cull_rect) = local_cull_rect else {
        return visual_rect;
    };
    let enclosing_visual_rect = visual_rect.enclosing();
    let contains_cull_rect = cull_rect.x >= enclosing_visual_rect.x
        && cull_rect.y >= enclosing_visual_rect.y
        && cull_rect.x + cull_rect.width <= enclosing_visual_rect.x + enclosing_visual_rect.width
        && cull_rect.y + cull_rect.height <= enclosing_visual_rect.y + enclosing_visual_rect.height;
    if contains_cull_rect {
        visual_rect.intersection(cull_rect)
    } else {
        visual_rect
    }
}

// LayoutImage::MutableForPainting::UpdatePaintedRect invalidates the image's
// DisplayItemClient when this value changes. The retained fragment payload is
// Rechrom's package-boundary owner for the same LayoutImage paint lifecycle
// value. Returning `true` lets the caller reject the old drawing before
// PaintController can move it into the new artifact.
// cpp: core/layout/layout_image.cc:411-421
// cpp: core/paint/image_painter.cc:167-173
fn UpdateImagePaintedRect(node: PaintObject<'_, '_>, visual_rect: PaintRect) -> bool {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let painted_rect = FragmentPaintRect {
        offset: Offset {
            x: visual_rect.x,
            y: visual_rect.y,
        },
        size: Size {
            width: visual_rect.width,
            height: visual_rect.height,
        },
    };
    fragment.UpdateImagePaintedRect(painted_rect)
}

fn UseCachedImageDrawingIfPossible(
    context: &RefCell<PaintContext<'_>>,
    node: PaintObject<'_, '_>,
    phase: PaintPhase,
    painted_rect_changed: bool,
) -> bool {
    !painted_rect_changed
        && DrawingRecorder::UseCachedDrawingIfPossible(
            context,
            node,
            DisplayItemIdType::PaintPhaseToDrawingType(phase),
        )
}

// Source: core/html/canvas/image_element_base.cc:232-248 and
// core/paint/image_painter.cc:255-261.
fn ImageDecodingModeForPainting(
    fragment: &FragmentPaintData,
    image: &PaintImage,
) -> image_resource::ImageDecodingMode {
    let previous = fragment.ReplaceImageLastPaintedId(image.paint_image_id);
    let content_transitioned = previous != image_resource::PaintImageId::INVALID
        && image.paint_image_id != image_resource::PaintImageId::INVALID
        && previous != image.paint_image_id;
    if content_transitioned
        && fragment.paint.ImageDecodingMode() == image_resource::ImageDecodingMode::kUnspecified
    {
        image_resource::ImageDecodingMode::kSync
    } else {
        fragment.paint.ImageDecodingMode()
    }
}

// Chromium: box_fragment_painter.cc:851-856. Table rows/sections paint their
// descendants but never contribute an ordinary scroll hit-test display item.
fn ShouldRecordHitTestData(display: Display) -> bool {
    !matches!(
        display,
        Display::kTableRow
            | Display::kTableSection
            | Display::kTableHeaderGroup
            | Display::kTableFooterGroup
    )
}

// Source: box_painter_base.cc:1797-1823. These cases deliberately repaint
// while paint-under-invalidation diagnostics are enabled because their source
// state may change before an ordinary invalidation reaches Paint.
fn ShouldSkipPaintUnderInvalidationChecking(fragment: &FragmentPaintData) -> bool {
    fragment
        
        .pre_paint_invalidation
        .should_delay_full_paint_invalidation
        || fragment.paint.FormControl().is_some_and(|control| {
            control.appearance == layout_style::style::appearance::AppearanceValue::kMediaSlider
                || (control.is_progress && control.indeterminate)
        })
}

fn PaintsCaretBeforeChildren(shape: Option<CaretShape>, unscaled_text_combine_caret: bool) -> bool {
    shape == Some(CaretShape::kBlock) || unscaled_text_combine_caret
}

fn PaintsCaretAfterChildren(shape: Option<CaretShape>, unscaled_text_combine_caret: bool) -> bool {
    shape.is_some() && shape != Some(CaretShape::kBlock) && !unscaled_text_combine_caret
}

impl<'n, 'f, 'c, 'o> BoxFragmentPainter<'n, 'f, 'c, 'o> {
    /// The paint resources of the painted object's document (Chromium reads
    /// them from its Document / LocalFrame / LocalFrameView).
    fn DocumentResources(&self) -> Option<&'n PaintResources> {
        self.node.DocumentResources().map(|resources| &**resources)
    }

    /// The painted object's FragmentData::PaintOffset() (see
    /// FragmentPaintOffset).
    fn PaintOffset(&self) -> Offset {
        FragmentPaintOffset(self.node, self.fragment_data)
    }

    fn PixelSnappedRect(&self, rect: &PaintRect) -> PaintRect {
        FragmentPixelSnappedRect(self.node, self.fragment_data, rect)
    }

    fn EnclosingRect(&self, rect: PaintRect) -> PaintRect {
        FragmentEnclosingRect(self.node, self.fragment_data, rect)
    }

    fn PixelSnappedOffset(&self, offset: Offset) -> Offset {
        FragmentPixelSnappedOffset(self.node, self.fragment_data, offset)
    }

    // box_fragment_painter.cc:2016-2021,2121-2132, drawing_recorder.cc:28-50.
    // Cull before recording a drawing. Once open, it must describe the
    // entire item, even when only part of it intersects today's cull rect.
    fn IsVisible(&self, rect: &PaintRect) -> bool {
        self.context.borrow().InDrawingRecorder()
            || IsVisibleInCullRect(FragmentSelfCullRect(self.node, self.fragment_data), rect)
    }

    // Source: box_painter.cc:18-35 and box_fragment_painter.cc:3032-3048.
    pub fn RecordRegionCaptureAndTrackedElementData(&self) {
        let fragment = self
            .node
            .Fragment()
            .expect("element capture metadata requires a fragment");
        if fragment.paint.RegionCaptureCropId().is_none()
            && fragment.paint.TrackedElementSubRects().is_empty()
        {
            return;
        }
        let paint_rect = PixelSnappedBorderBoxRect(self.node, self.fragment_data, fragment.ViewSize());
        self.RecordRegionCaptureAndTrackedElementDataForClient(
            paint_rect,
            fragment.paint.DisplayItemClientId(),
            crate::paint_chunker::DisplayItemClientInfo::from_fragment(fragment),
        );
    }

    fn RecordRegionCaptureAndTrackedElementDataForClient(
        &self,
        paint_rect: PaintRect,
        client_id: u64,
        client: crate::paint_chunker::DisplayItemClientInfo,
    ) {
        let fragment = self
            .node
            .Fragment()
            .expect("element capture metadata requires a fragment");
        let mut context = self.context.borrow_mut();
        if let Some(crop_id) = fragment.paint.RegionCaptureCropId() {
            context.RecordRegionCaptureDataWithClient(
                self.node, client_id, client, crop_id, paint_rect,
            );
        }
        if !fragment.paint.TrackedElementSubRects().is_empty() {
            context.RecordTrackedElementDataWithClient(
                self.node,
                client_id,
                client,
                paint_rect,
                &fragment.paint.TrackedElementSubRects(),
            );
        }
    }

    // Source: box_fragment_painter.cc:1440-1444 and
    // object_painter.cc:137-158. Background hit-test data follows the same
    // ordinary/scrolling display-item client split as the painted background.
    fn RecordHitTestDataForClient(
        &self,
        paint_info: &PaintInfo<'c, 'o>,
        paint_rect: PaintRect,
        client_id: u64,
        client: crate::paint_chunker::DisplayItemClientInfo,
    ) {
        let fragment = self
            .node
            .Fragment()
            .expect("box hit-test metadata requires a fragment");
        if paint_info.ShouldOmitCompositingInfo()
            || !StyleIsVisible(FragmentStyle(fragment))
            || !ShouldRecordHitTestData(fragment.paint.Display())
        {
            return;
        }
        self.context.borrow_mut().RecordHitTestDataWithClient(
            self.node,
            client_id,
            client,
            paint_rect,
            GetHitTestOpaqueness(fragment),
        );
    }

    // Chromium constructors: box_fragment_painter.h:40-46,114-119,346-388.
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        // The occurrence's FragmentData, resolved once per painted object.
        // The registry of the painter families this box painter calls into
        // (the recording's PainterRegistry), read once per painter.
        let painters = context.borrow().Painters();
        Self { node, context, fragment_data: node.FragmentData(), painters }
    }

    // Chromium: box_fragment_painter.h:57-60; box_fragment_painter.cc:615-641.
    pub fn ShouldPaintFragment(
        node: PaintObject<'n, 'f>,
        paint_info: &PaintInfo<'c, 'o>,
    ) -> bool {
        // ShouldPaint reads only the state's cull rect and paint offset. When
        // the full ScopedPaintState would install no chunk properties and no
        // drawing translation, entering it has no other effect, so the gate
        // tests the cull alone; otherwise it keeps the scope's chunk-state
        // effect, as PaintInternal enters the state before ShouldPaint
        // (box_fragment_painter.cc:615-641).
        if crate::scoped_paint_state::ScopedPaintState::InstallsNothing(node, paint_info) {
            let paint_state =
                crate::scoped_paint_state::ScopedPaintState::ForCullTest(node, paint_info);
            return Self::ShouldPaintWithState(node, &paint_state);
        }
        let paint_state = crate::scoped_paint_state::ScopedPaintState::new(node, paint_info);
        Self::ShouldPaintWithState(node, &paint_state)
    }

    /// BoxFragmentPainter::PaintInternal of a MathML operator paints the
    /// stretched glyph itself and skips its inline children
    /// (box_fragment_painter.cc:1016-1018). One read per parent visit; the
    /// per-child test is `ShouldPaintChildFragment`.
    pub fn SuppressesFragmentItemChildren(parent: PaintObject<'_, '_>) -> bool {
        parent
            .SourceCursor()
            .and_then(|cursor| cursor.GetMathMLPaintInfo())
            .is_some_and(|info| !info.IsRadicalOperator())
    }

    // Chromium: box_fragment_painter.cc:2016-2022,2059-2064,2106-2119.
    // FragmentItems are resident PaintTree children in Rechrom. Their source
    // ink overflow remains fragment-local while `paint_offset` is the source
    // `paint_offset + item.OffsetInContainerFragment()` value.
    pub fn ChildIntersectsCullRect(
        node: PaintObject<'_, '_>,
        paint_info: &PaintInfo<'_, '_>,
    ) -> bool {
        let Some(fragment) = node.Fragment() else {
            return true;
        };
        // PaintText performs the source HasSelection exception after resolving
        // the actual selection range. Admit line breaks to that exact check.
        if fragment.ViewIsLineBreak() {
            return true;
        }
        // SVGShapePainter/SVGContainerPainter own SVG geometry culling against
        // their transformed visual bounds. SVG model objects are not
        // FragmentItems, and their anonymous zero-sized NG boxes must not
        // suppress those source culls while the parent walks resident
        // children. Chromium: svg_shape_painter.cc:52-64 and
        // svg_container_painter.cc:36-90.
        if fragment.paint.SvgShape().is_some()
            || matches!(
                fragment.paint.SourceKind(),
                NodeKind::kSvgGroup | NodeKind::kSvgViewportContainer | NodeKind::kSvgImage
            )
        {
            return true;
        }
        let Some(rect) = fragment.ViewInkOverflow() else {
            return true;
        };
        let paint_offset = FragmentPaintOffset(node, node.FragmentData());
        // Chromium: box_fragment_painter.cc:1923-1936. Soft wraps and <br>
        // may paint outside a line item's inline-direction ink overflow, so a
        // line-box child is culled only in the block direction. Ordinary
        // FragmentItems keep the full-rectangle admission below.
        if fragment.ViewKind() == FragmentKind::kLine {
            let cull = paint_info.GetCullRect();
            return match fragment.paint.WritingMode() {
                paint_input_types::layout_input::WritingMode::kHorizontalTb => {
                    let y = paint_offset.y + rect.offset.y;
                    cull.IntersectsVerticalRange(y, y + rect.size.height)
                }
                _ => {
                    let x = paint_offset.x + rect.offset.x;
                    cull.IntersectsHorizontalRange(x, x + rect.size.width)
                }
            };
        }
        let local_rect = PaintRect {
            x: rect.offset.x,
            y: rect.offset.y,
            width: rect.size.width,
            height: rect.size.height,
        };
        paint_info.IntersectsCullRect(local_rect, paint_offset)
    }

    // Chromium: box_fragment_painter.cc:1016-1018. MathMLPainter records the
    // stretched operator glyph itself, so the ordinary line-item traversal
    // must not paint the operator's source text a second time. Physical box
    // children remain independently traversable.
    pub fn ShouldPaintChildFragment(parent: PaintObject<'_, '_>, child: PaintObject<'_, '_>) -> bool {
        if !Self::SuppressesFragmentItemChildren(parent) {
            return true;
        }
        let child = child
            .Fragment()
            .expect("PrePaint node must own a fragment");
        !matches!(
            child.ViewKind(),
            FragmentKind::kLine | FragmentKind::kText | FragmentKind::kGeneratedText
        ) && !child.ViewIsInlineBox()
    }

    // Chromium: box_fragment_painter.cc:615-620,643-669,2122-2133.
    pub fn PaintFragment(node: PaintObject<'n, 'f>, paint_info: &PaintInfo<'c, 'o>) {
        let paint_state = crate::scoped_paint_state::ScopedPaintState::new(node, paint_info);
        if !Self::ShouldPaintWithState(node, &paint_state) {
            return;
        }
        Self::new(node, paint_info.context).Paint(paint_state.GetPaintInfo());
    }

    /// PaintFragment for a node whose ShouldPaintFragment(node, paint_info)
    /// the caller has just evaluated to true with this same PaintInfo.
    /// Chromium's BoxFragmentPainter::PaintInternal tests ShouldPaint once
    /// per paint (box_fragment_painter.cc:615-641); Rechrom's paint_walk
    /// mirrors that gate before its resident child traversal, so the
    /// recording entry must not export and test the filtered ink overflow a
    /// second time. The cull test reads only the node's own cull rect and
    /// paint offset, so the earlier answer is exact. The caller has also
    /// established !ViewHidden() and ViewCanPaintFragmentOccurrence() (the
    /// walk's entry gate), which the recording entry does not repeat.
    pub fn PaintFragmentAdmitted(node: PaintObject<'n, 'f>, paint_info: &PaintInfo<'c, 'o>) {
        let paint_state = crate::scoped_paint_state::ScopedPaintState::new(node, paint_info);
        debug_assert!(Self::ShouldPaintWithState(node, &paint_state));
        Self::new(node, paint_info.context).PaintWithEntry(paint_state.GetPaintInfo(), true);
    }

    fn ShouldPaintWithState(
        node: PaintObject<'_, '_>,
        paint_state: &crate::scoped_paint_state::ScopedPaintState<'_, '_, '_, '_>,
    ) -> bool {
        let fragment = node
            .Fragment()
            .expect("paint tree node has a fragment");
        if fragment.IsPaginatedRoot() {
            return true;
        }
        // SVGShapePainter performs its own transformed visual-bounds cull.
        // The resident NG box for a shape has no CSS box ink overflow.
        // So does SVGImagePainter (svg_image_painter.cc:59-69); its resident
        // NG box is zero-sized as well.
        if fragment.paint.SvgShape().is_some()
            || fragment.paint.SourceKind() == NodeKind::kSvgImage
        {
            return true;
        }
        let Some(rect) = fragment.FilteredInkOverflowRect() else {
            // Standalone synthetic fragments have no source LayoutObject from
            // which to export filtered overflow. Conservatively admit them;
            // source paint inputs always carry the exact rectangle.
            return true;
        };
        let mut local_rect = PaintRect {
            x: rect.offset.x,
            y: rect.offset.y,
            width: rect.size.width,
            height: rect.size.height,
        };
        // ReplacedPainter::ShouldPaint unions LocalSelectionVisualRect so an
        // inline selection that extends beyond ordinary ink remains admitted.
        // cpp: core/paint/replaced_painter.cc:410-413
        if let Some(selection_rect) = fragment.paint.ReplacedLocalSelectionVisualRect() {
            local_rect.union(PaintRect {
                x: selection_rect.offset.x,
                y: selection_rect.offset.y,
                width: selection_rect.size.width,
                height: selection_rect.size.height,
            });
        }
        paint_state.LocalRectIntersectsCullRect(local_rect)
    }

    // Chromium: box_fragment_painter.cc:768-781. A block caret overlaps the
    // following glyph, so it is recorded before descendant text.
    pub fn PaintFragmentBeforeChildren(
        node: PaintObject<'n, 'f>,
        paint_info: &PaintInfo<'c, 'o>,
    ) {
        if paint_info.phase != PaintPhase::kForeground {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("paint tree node has a fragment");
        // The caret tests read the recording's caret state before any
        // fragment query; every operand is pure, so the order of the
        // conjunction does not change its value. paint_walk calls this hook
        // only for a node its entry gate found not hidden for paint.
        let (has_caret, caret_shape) = {
            let context = paint_info.context.borrow();
            (context.caret.is_some(), context.caret_shape)
        };
        let paints_caret = caret_shape == Some(CaretShape::kBlock)
            || (has_caret
                && fragment.paint.IsTextCombine()
                && HasTextCombineTransform(node, node.FragmentData()));
        if paints_caret && fragment.paint.HasSource() && IsVisibleToPaintNotHidden(fragment) {
            crate::caret_display_item_client::PaintCaret(node, paint_info.context);
        }
        let drag_caret_shape = paint_info
            .context
            .borrow()
            .drag_caret
            .and_then(|state| state.native.map(|native| native.shape));
        if PaintsCaretBeforeChildren(
            drag_caret_shape,
            fragment.paint.IsTextCombine() && HasTextCombineTransform(node, node.FragmentData()),
        ) && fragment.paint.HasSource()
            && IsVisibleToPaintNotHidden(fragment)
        {
            crate::caret_display_item_client::PaintDragCaret(node, paint_info.context);
        }
    }

    // Rechrom's paint_walk owns Chromium's in-method child traversal. This
    // hook owns only the corresponding post-children caret, overflow-control,
    // table and frameset recording work.
    pub fn PaintFragmentAfterChildren(node: PaintObject<'n, 'f>, paint_info: &PaintInfo<'c, 'o>) {
        let _properties = if node
            .Fragment()
            .is_some_and(|fragment| fragment.paint.IsTextCombine())
            && HasTextCombineTransform(node, node.FragmentData())
        {
            paint_artifact::ScopedPaintChunkProperties::text_combine_parent(
                paint_info.context,
                node,
                paint_info.phase,
            )
        } else {
            paint_artifact::ScopedPaintChunkProperties::properties_only(
                paint_info.context,
                node,
            )
        };
        Self::new(node, paint_info.context).PaintAfterChildren(paint_info);
    }

    // Recording bridge for SVGModelObjectPainter::PaintOutline
    // (svg_model_object_painter.cc:55-71). The caller has released
    // ScopedSVGPaintState while retaining the SVG transform.
    pub fn PaintSVGOutline(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) {
        Self::new(node, context).PaintOutline(PaintPhase::kSelfOutlineOnly);
    }

    // Chromium: box_fragment_painter.h:62; box_fragment_painter.cc:643-662.
    fn Paint(&self, paint_info: &PaintInfo<'c, 'o>) {
        self.PaintWithEntry(paint_info, false);
    }

    /// `Paint`; `walk_admitted` means paint_walk's PaintWithPhase gate has
    /// just established !ViewHidden() and ViewCanPaintFragmentOccurrence()
    /// for this node, so those pure entry tests are not read again.
    fn PaintWithEntry(&self, paint_info: &PaintInfo<'c, 'o>, walk_admitted: bool) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // Rechrom has no BorderShape painter yet; a sourceless synthetic
        // fragment has no style to carry one.
        if fragment.Style().is_some_and(|style| style.HasBorderShape()) {
            panic!("unsupported CSS border-shape paint path");
        }
        let text_combine = fragment.paint.IsTextCombine();
        if fragment.paint.IsSVGHiddenContainer()
            || (!fragment.paint.HasSource() && !text_combine)
            || (!walk_admitted
                && (fragment.ViewHidden() || !fragment.ViewCanPaintFragmentOccurrence()))
        {
            return;
        }
        // cpp: core/layout/layout_image.cc:302-314. LayoutImage performs its
        // animated reuse check after delegating to ImagePainter::Paint, even
        // when that painter emits no image drawing. Retain the exact paint
        // entry fact for the document-owned UseCounter coordinator.
        if fragment.paint.ReplacedIsImage() {
            if let Some(image_id) = fragment.DocumentStyleResources().image_resource_id {
                self.context.borrow_mut().RecordPaintedLayoutImage(image_id);
            }
        }
        if text_combine {
            // Chromium paints the anonymous wrapper's compressed text during
            // child traversal, then restores its affine transform before
            // TextCombinePainter records the parent's decorations/emphasis.
            // PaintAfterChildren owns that source ordering in Rechrom.
            return;
        }
        self.PaintObject(paint_info);
    }

    // Source: box_fragment_painter.cc:1446-1450 and box_painter.cc:37-122.
    // BoxFragmentPainter::PaintBoxDecorationBackground records this after the
    // non-scrolling background so background layer squashing is unchanged,
    // and before PaintInternal's contents-space pass paints the scrolling
    // background. The current scoped properties are the local border box;
    // the payload points at the real contents ScrollTranslation. Rechrom
    // paints both passes in one PaintObject, so `recorded` keeps the single
    // record Chromium makes in the border-box pass.
    fn RecordScrollHitTest(
        &self,
        paint_info: &PaintInfo<'c, 'o>,
        is_visible: bool,
        kind: FragmentKind,
        recorded: &std::cell::Cell<bool>,
    ) {
        if recorded.replace(true) {
            return;
        }
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        if paint_artifact::paint_phase::ShouldPaintSelfBlockBackground(paint_info.phase)
            && is_visible
            && kind == FragmentKind::kBox
            && ShouldRecordHitTestData(fragment.paint.Display())
            && fragment.ViewHasScrollContainer()
            && ShouldRecordScrollHitTestDataForPaint(
                paint_info.ShouldOmitCompositingInfo(),
                fragment.paint.CanvasDrawElementEnabled(),
                fragment.paint.IsInCanvasSubtree(),
            )
        {
            let translation = FragmentContentsTransform(self.node, self.fragment_data);
            if paint_artifact::property_cell::with_access(|access| translation.ScrollNode(access).is_some()) {
                let opaqueness = GetHitTestOpaqueness(fragment);
                self.context.borrow_mut().RecordScrollHitTestData(
                    self.node,
                    DecorationVisualRectFor(self.node, self.fragment_data),
                    opaqueness,
                    translation,
                    PaintRect::default(),
                );
                if opaqueness != PaintHitTestOpaqueness::Transparent {
                    ScrollableAreaPainter::new(self.node, self.context)
                        .RecordResizerScrollHitTestData();
                }
            }
        }
    }

    // Chromium: box_fragment_painter.h:63-66; box_fragment_painter.cc:858-959.
    fn PaintObject(&self, paint_info: &PaintInfo<'c, 'o>) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let phase = paint_info.phase;
        let scroll_hit_test_recorded = std::cell::Cell::new(false);
        // PaintObject runs only after Paint's entry test rejected a fragment
        // hidden for paint.
        let is_visible = IsVisibleToPaintNotHidden(fragment);
        if phase == PaintPhase::kForcedColorsModeBackplate {
            if fragment.ViewIsInlineFormattingContext() && fragment.paint.InForcedColorsMode() {
                self.PaintBackplate();
            }
            return;
        }
        // One read per PaintObject of the resident fragment's type facts
        // (PhysicalFragment::Type/IsInlineBox, LayoutObject node kind), as
        // BoxFragmentPainter reads them from its fragment member.
        let kind = fragment.ViewKind();
        let source_kind = fragment.paint.SourceKind();
        let is_inline_box = fragment.ViewIsInlineBox();
        if phase == PaintPhase::kMask {
            if is_visible
                && matches!(
                    kind,
                    FragmentKind::kText | FragmentKind::kGeneratedText
                )
            {
                self.PaintText(paint_info);
            } else if is_visible {
                self.PaintMask(DisplayItemIdType::PaintPhaseToDrawingType(
                    PaintPhase::kMask,
                ));
            }
            return;
        }
        if matches!(
            phase,
            PaintPhase::kSelectionDragImage | PaintPhase::kTextClip
        ) && matches!(
            kind,
            FragmentKind::kText | FragmentKind::kGeneratedText
        ) {
            if is_visible {
                self.PaintText(paint_info);
            }
            return;
        }
        if source_kind == NodeKind::kFrameSet {
            return;
        }
        if phase == PaintPhase::kForeground
            && kind == FragmentKind::kBox
            && is_inline_box
        {
            (self.painters.paint_inline_box_fragment)(self.node, paint_info);
        }
        if phase == PaintPhase::kForeground && kind == FragmentKind::kLine {
            (self.painters.paint_line_box_fragment)(self.node, paint_info);
        }
        // SVGContainerPainter paints content/effects/outline, never CSS box
        // decoration. The LayoutBox fragment storage ABI does not make a
        // nested SVG viewport into a CSS border/background box.
        if paint_artifact::paint_phase::ShouldPaintSelfBlockBackground(phase)
            && is_visible
            && !matches!(
                source_kind,
                NodeKind::kSvgGroup | NodeKind::kSvgViewportContainer
            )
            && kind == FragmentKind::kBox
            && !is_inline_box
            && fragment.ViewEstablishesPaintState()
        {
            // ViewPainter queries the current chunk before recording the root
            // background. A later query would observe the drawing we are
            // about to append and spuriously turn every root into a special
            // hit-test client.
            let records_background_hit_test = !fragment.paint.IsLayoutView()
                || paint_info.IsPaintingBackgroundInContentsSpace()
                || fragment.paint.EffectiveAllowedTouchAction() != foundation::TouchAction::kAuto
                || fragment.paint.InsideBlockingWheelEventHandler()
                || FragmentStyle(fragment).PointerEvents() == ::style_values::EPointerEvents::kNone
                || self
                    .context
                    .borrow()
                    .CurrentChunkIsNonEmptyAndTransparentToHitTest();
            // ViewPainter::PaintBoxDecorationBackground paints no background
            // for the paginated LayoutView itself. Each selected page
            // container owns the `@page` background instead.
            if fragment.IsPaginatedRoot() {
                return;
            }
            if fragment.IsPageContainer() {
                self.PaintPageContainerBackground(paint_info);
                return;
            }
            // Source: box_fragment_painter.cc PaintInternal (the two
            // PaintObject calls) and view_painter.cc
            // PaintBoxDecorationBackground. The scroll hit test is recorded
            // at the end of the border-box pass, before the contents-space
            // pass paints the scrolling background. ViewPainter paints the
            // root backdrop (PaintRootGroup, always in the LayoutView's
            // ContentsProperties) and the root element group in the
            // contents-space pass, so for the root the scroll hit test comes
            // first; the backdrop then shares the scrolling contents layer
            // with the document instead of being split from it by the
            // scroll hit test layer.
            if self.node.is_root() {
                self.RecordScrollHitTest(paint_info, is_visible, kind, &scroll_hit_test_recorded);
            }
            if self.node.is_root() && !paint_info.ShouldSkipBackground() {
                // ViewPainter::PaintBoxDecorationBackground reads the
                // LayoutView's propagated background once and hands the same
                // facts to PaintRootGroup / PaintRootElementGroup
                // (view_painter.cc:76-262). Read the live canvas selection
                // once here instead of once per helper.
                let canvas = if fragment.paint.BackgroundTransfersToView() {
                    CanvasBackground(self.node)
                } else {
                    None
                };
                // The scrolling-contents view background rect, shared by the
                // root group and the scrolling canvas record.
                let view_background_rect = std::cell::OnceCell::new();
                // view_painter.cc PaintBoxDecorationBackground: the root
                // element group and the contents-space hit-test data share
                // `root_element_background_painting_state` (ContentsProperties,
                // or the root element's state when a separate backdrop is
                // painted).
                let mut root_element_background_state = None;
                if let Some(canvas) = canvas {
                    let background_state =
                        CanvasBackgroundPaintStateFor(self.node, self.fragment_data, &canvas);
                    root_element_background_state = Some(background_state.clone());
                    let contents = FragmentContentsProperties(self.node, self.fragment_data);
                    let paints_separate_backdrop = !background_state.same_nodes(&contents);
                    let paints_separate_effect = !background_state
                        .effect
                        .lifecycle
                        .same_node(&contents.effect.lifecycle);
                    if browser_tracing::enabled() {
                        browser_tracing::instant(
                            "paint_record",
                            "Paint.RootBackgroundState",
                            &[
                                ("separate_backdrop", paints_separate_backdrop as u8 as f64),
                                ("separate_effect", paints_separate_effect as u8 as f64),
                                (
                                    "same_transform",
                                    background_state
                                        .transform
                                        .lifecycle
                                        .same_node(&contents.transform.lifecycle)
                                        as u8 as f64,
                                ),
                            ],
                        );
                    }
                    if paints_separate_backdrop {
                        self.PaintRootGroupWithRect(phase, &view_background_rect);
                    }
                    self.PaintCanvasBackgroundWithState(
                        paint_info,
                        &canvas,
                        &view_background_rect,
                        background_state,
                        paints_separate_backdrop,
                        paints_separate_effect,
                    );
                } else {
                    self.PaintRootGroupWithRect(phase, &view_background_rect);
                }
                // view_painter.cc PaintBoxDecorationBackground: in the
                // contents-space pass `paints_hit_test_data` is true, and
                // after the root groups it records
                // RecordHitTestData(pixel_snapped_background_rect,
                // *background_client) (the scrolling background client) in
                // the root element background state. The LayoutView's opaque
                // hit-test rect covers the backdrop drawing, so the chunk
                // that shares the scrolling contents layer stays opaque to hit
                // testing. The border-box pass keeps only the special-case
                // record below (records_background_hit_test).
                if let Some(scroll) = fragment.ViewScrollContainer() {
                    if let Some(client) =
                        crate::paint_chunker::DisplayItemClientInfo::from_scrolling_background(
                            fragment,
                        )
                    {
                        let contents_rect = *view_background_rect.get_or_init(|| {
                            ViewBackgroundRect(self.node, self.fragment_data, true)
                        });
                        let (state, rect) = match root_element_background_state {
                            Some(state) => {
                                let rect = ViewBackgroundRectInState(
                                    self.node,
                                    self.fragment_data,
                                    contents_rect,
                                    &state,
                                );
                                (state, rect)
                            }
                            None => (
                                FragmentContentsProperties(self.node, self.fragment_data),
                                contents_rect,
                            ),
                        };
                        if let Some(rect) = rect {
                            // view_painter.cc:207-212: the chunk is keyed by
                            // the scrolling background client.
                            let id = CanvasBackgroundDisplayItemIdForClient(
                                self.node,
                                scroll.scrolling_background_client_id,
                                DisplayItemIdType::kDocumentBackground,
                                0,
                            );
                            let _properties =
                                paint_artifact::ScopedPaintChunkProperties::with_client(
                                    self.context,
                                    state,
                                    id,
                                    client,
                                );
                            self.RecordHitTestDataForClient(
                                paint_info,
                                rect,
                                scroll.scrolling_background_client_id,
                                client,
                            );
                        }
                    }
                }
            }
            let composites_fixed_background = UsesCompositedFixedBackground(self.node, self.fragment_data);
            if composites_fixed_background {
                self.PaintCompositedFixedBackground(paint_info);
            }
            // Chromium constructs one BoxDecorationData before consulting the
            // drawing cache. Background, border, shadow and theme decisions
            // must therefore stay coupled to the same PaintInfo flags.
            let mut decoration_data = BoxDecorationData::new(self.node, paint_info);
            if !fragment.paint.BackgroundPaintLocation().PaintsBorderBox()
                || composites_fixed_background
            {
                decoration_data = decoration_data.WithoutBackground();
            }
            // TablePainter::WillCheckColumnBackgrounds (table_painters.cc):
            // a column geometry whose LayoutBox's StyleRef() has a
            // background, read from the table fragment's column geometries.
            let table_checks_column_backgrounds = self
                .node
                .SourceCursor()
                .and_then(|cursor| cursor.TableColumnGeometries())
                .is_some_and(|columns| {
                    columns.iter().any(|column| {
                        unsafe { column.node.GetLayoutBox().as_ref() }.is_some_and(|column_box| {
                            let style = column_box.StyleRef();
                            StyleVisitedColor(style, ColorLonghand::kBackgroundColor).alpha
                                > 0.0
                                || style.HasBackgroundImage()
                        })
                    })
                });
            let has_box_decoration =
                decoration_data.ShouldPaint() || table_checks_column_backgrounds;
            let skip_under_invalidation_cache = self
                .context
                .borrow()
                .PaintUnderInvalidationCheckingEnabled()
                && ShouldSkipPaintUnderInvalidationChecking(fragment);
            let cache_skipper =
                skip_under_invalidation_cache.then(|| DisplayItemCacheSkipper::new(self.context));
            let cached_box_decoration = has_box_decoration
                && DrawingRecorder::UseCachedDrawingIfPossible(
                    self.context,
                    self.node,
                    DisplayItemIdType::kBoxDecorationBackground,
                );
            // The visual rect only bounds a new DrawingRecorder
            // (box_fragment_painter.cc:1534-1540); a cached decoration never
            // reads it, so it is computed on the recording path alone.
            let background_recorder = (has_box_decoration && !cached_box_decoration).then(|| {
                DrawingRecorder::new(
                    self.context,
                    self.node,
                    DisplayItemIdType::kBoxDecorationBackground,
                    DecorationVisualRectFor(self.node, self.fragment_data),
                )
            });
            // BoxFragmentPainter::PaintBoxDecorationBackgroundWithRect
            // (box_fragment_painter.cc): a fieldset goes to FieldsetPainter,
            // every other box to PaintBoxDecorationBackgroundWithRectImpl,
            // which consults ThemePainter for a box with an appearance.
            let is_fieldset = fragment.IsFieldsetContainer();
            // Control appearance, independent of whether PaintController
            // moved the previous BoxDecorationBackground record into this
            // artifact; it also gates the contents-space background below.
            let theme_owns_decoration = decoration_data.HasAppearance();
            if !cached_box_decoration {
                if is_fieldset {
                    if decoration_data.ShouldPaint() {
                        (self.painters.paint_fieldset_box_decoration_background)(
                            self.node,
                            paint_info,
                            &decoration_data,
                        );
                    }
                } else {
                    self.PaintCssBoxDecoration(paint_info, &decoration_data);
                }
            }
            // Official TablePainter::PaintBoxDecorationBackground (.cc:421)
            // paints all column backgrounds inside the table's surrounding
            // BoxDecorationBackground recorder, not a record per column/cell.
            if !cached_box_decoration && table_checks_column_backgrounds {
                (self.painters.paint_table_column_backgrounds)(self.node, paint_info);
            }
            drop(background_recorder);
            drop(cache_skipper);
            if fragment.paint.BackgroundPaintLocation().PaintsBorderBox() {
                let painting_contents = paint_info.IsPaintingBackgroundInContentsSpace();
                let paint_rect = if fragment.paint.IsLayoutView() {
                    ViewBackgroundRect(self.node, self.fragment_data, painting_contents)
                        .unwrap_or_else(|| PixelSnappedBorderBoxRect(self.node, self.fragment_data, fragment.ViewSize()))
                } else {
                    PixelSnappedBorderBoxRect(self.node, self.fragment_data, fragment.ViewSize())
                };
                let scrolling_client = painting_contents
                    .then(|| {
                        let scroll = fragment.ViewScrollContainer()?;
                        let client =
                            crate::paint_chunker::DisplayItemClientInfo::from_scrolling_background(
                                fragment,
                            )?;
                        Some((scroll.scrolling_background_client_id, client))
                    })
                    .flatten();
                let (background_client_id, background_client) = scrolling_client.unwrap_or((
                    fragment.paint.DisplayItemClientId(),
                    crate::paint_chunker::DisplayItemClientInfo::from_fragment(fragment),
                ));
                if !(paint_info.IsPaintingBackgroundInContentsSpace()
                    && paint_info.ShouldSkipBackground())
                {
                    self.RecordRegionCaptureAndTrackedElementDataForClient(
                        paint_rect,
                        background_client_id,
                        background_client,
                    );
                }
                if records_background_hit_test {
                    self.RecordHitTestDataForClient(
                        paint_info,
                        paint_rect,
                        background_client_id,
                        background_client,
                    );
                }
            }
            // BoxFragmentPainter::PaintBoxDecorationBackground records the
            // scroll hit test after the border-box (non-scrolling)
            // background and its hit-test data, and PaintInternal paints the
            // overflow controls and the contents-space background after it.
            self.RecordScrollHitTest(paint_info, is_visible, kind, &scroll_hit_test_recorded);
            // Chromium paints non-overlay controls before the scrolling
            // background so that background and contents can share their
            // scrolling layer (box_fragment_painter.cc:739-750). The
            // post-children hook derives the same condition and skips the
            // duplicate late pass.
            if fragment.OverflowControls().is_some_and(|controls| {
                PaintsOverflowControlsBeforeContents(
                    paint_info.phase,
                    controls.ShouldOverflowControlsPaintAsOverlay(),
                )
            }) {
                ScrollableAreaPainter::new(self.node, self.context)
                    .PaintOverflowControls(paint_info);
            }
            if !theme_owns_decoration {
                let paints_contents = fragment.paint.BackgroundPaintLocation().PaintsContents();
                // LayoutBox::ScrollsOverflow (box_fragment_painter.cc:717) is
                // HasNonVisibleOverflow() && overflow auto/scroll; every such
                // box needs a local scroll node, so the scroll-container test
                // answers the common non-scroller case without the live
                // ScrollWidth/ScrollHeight/client-size export.
                let scrolls_overflow =
                    fragment.ViewHasScrollContainer() && fragment.ViewScrollsOverflow();
                if paints_contents || scrolls_overflow {
                    let _contents_properties =
                        crate::scoped_paint_state::ScopedBoxContentsPaintState::new(
                            paint_info, self.node,
                        );
                    if paints_contents {
                        self.PaintContentsBackground(paint_info);
                    } else if !fragment.paint.IsLayoutView() {
                        self.RecordScrollingContentsHitTestData(paint_info);
                    }
                    if decoration_data.ShouldPaintGapDecorations() {
                        self.PaintGapRules(phase);
                    }
                    if scrolls_overflow {
                        self.PaintColumnRules(phase);
                    }
                } else {
                    if decoration_data.ShouldPaintGapDecorations() {
                        self.PaintGapRules(phase);
                    }
                    self.PaintColumnRules(phase);
                }
            }
        }
        // A box whose decoration block did not run (no paint state of its
        // own, invisible decoration) still records its scroll hit test here.
        self.RecordScrollHitTest(paint_info, is_visible, kind, &scroll_hit_test_recorded);
        let _contents_properties = (matches!(
            phase,
            PaintPhase::kForeground | PaintPhase::kSelectionDragImage
        ) && kind == FragmentKind::kBox)
            .then(|| {
                crate::scoped_paint_state::ScopedBoxContentsPaintState::new(paint_info, self.node)
            });
        if phase == PaintPhase::kForeground
            && is_visible
            && matches!(
                kind,
                FragmentKind::kText | FragmentKind::kGeneratedText
            )
        {
            self.PaintText(paint_info);
        }
        // `box_fragment_.HasExtraMathMLPainting()` (box_fragment_painter.cc).
        if phase == PaintPhase::kForeground
            && is_visible
            && self
                .node
                .SourceCursor()
                .and_then(|cursor| cursor.BoxFragment())
                .is_some_and(|box_fragment| box_fragment.HasExtraMathMLPainting())
        {
            (self.painters.paint_mathml)(self.node, paint_info);
        }
        if phase == PaintPhase::kForeground && is_visible && fragment.paint.SvgShape().is_some() {
            if let Some(svg) = self.painters.SVG() {
                (svg.paint_shape)(self.node, paint_info);
            }
        }
        // A browser-owned remote view contributes a SurfaceDrawQuad at
        // the box's foreground paint position. Replaced elements have their
        // own painters for video, canvas and embedded local frames.
        if phase == PaintPhase::kForeground
            && is_visible
            && kind == FragmentKind::kBox
            && source_kind != NodeKind::kReplaced
            && fragment.ViewEstablishesPaintState()
            && !paint_info.ShouldOmitCompositingInfo()
        {
            let layer = self.context.borrow().ForeignLayerForNode(fragment.ViewNodeId());
            if let Some(layer) = layer {
                let rect = PixelSnappedBorderBoxRect(self.node, self.fragment_data, fragment.ViewSize());
                layer.SetBounds(paint_artifact::ForeignLayerSize {
                    width: rect.width,
                    height: rect.height,
                });
                paint_artifact::RecordForeignLayer(
                    &mut self.context.borrow_mut(),
                    DisplayItemId {
                        client_id: fragment.paint.DisplayItemClientId(),
                        r#type: DisplayItemIdType::kForeignLayerRemoteFrame,
                        fragment: self.node.DisplayItemFragment(),
                    },
                    crate::paint_chunker::DisplayItemClientInfo::from_fragment(fragment),
                    layer,
                    Offset { x: rect.x, y: rect.y },
                    paint_artifact::RasterEffectOutset::kNone,
                    None,
                );
            }
        }
        // LayoutSVGImage::Paint -> SVGImagePainter::Paint
        // (layout_svg_image.cc:197-200).
        if phase == PaintPhase::kForeground && is_visible && source_kind == NodeKind::kSvgImage {
            if let Some(svg) = self.painters.SVG() {
                (svg.paint_image)(self.node, paint_info);
            }
        }
        if matches!(
            phase,
            PaintPhase::kForeground | PaintPhase::kSelectionDragImage
        ) && is_visible
            && source_kind == NodeKind::kReplaced
            && fragment.ViewEstablishesPaintState()
            && (phase != PaintPhase::kSelectionDragImage
                || fragment.paint.ReplacedSelectionState() != SelectionState::kNone)
        {
            // cpp: core/layout/layout_replaced.cc:238-241
            // Source: image_painter.cc:59-60. ImagePainter delegates the
            // common box/background/border/outline pass to LayoutReplaced;
            // this point supplies only its replaced foreground contribution.
            let replaced_content = fragment.ReplacedContent();
            if replaced_content
                .as_ref()
                .is_some_and(|content| content.is_layout_embedded_content)
            {
                // EmbeddedContentPainter traversal belongs to paint_walk.
            } else if replaced_content
                .as_ref()
                .is_some_and(|content| content.is_canvas)
            {
                (self.painters.paint_canvas_replaced)(self.node, paint_info);
            } else if replaced_content
                .as_ref()
                .is_some_and(|content| content.is_video && !content.video_uses_poster)
                && (paint_info.ShouldOmitCompositingInfo()
                    || (phase == PaintPhase::kForeground
                        && self
                            .context
                            .borrow()
                            .ForeignLayerForNode(fragment.ViewNodeId())
                            .is_some()))
            {
                (self.painters.paint_video_replaced)(self.node, paint_info);
            } else {
                self.PaintReplaced(paint_info);
            }
        }
        if PaintsSelfOutlineBeforeChildren(phase)
            && is_visible
            && !self.painters.OwnsSVGPaintScope(self.node, source_kind)
            && kind == FragmentKind::kBox
            && fragment.ViewEstablishesPaintState()
        {
            self.PaintOutline(phase);
        }
        // Source: image_painter.cc:62-64. The specialized image-map focus
        // ring follows LayoutReplaced's ordinary outline contribution.
        if phase == PaintPhase::kOutline
            && is_visible
            && fragment.paint.ReplacedIsImage()
            && fragment.ViewEstablishesPaintState()
        {
            self.PaintAreaElementFocusRing();
        }
    }

    // Blink box_fragment_painter.cc:1343-1370 and
    // box_painter_base.cc:1777-1795: one source client/phase records the
    // mask FillLayers and optional mask-box-image after contents.
    // DrawingRecorder paints the actual mask-image source after the contents.
    // Chromium: box_fragment_painter.h:193; box_fragment_painter.cc:1343-1369.
    pub fn PaintMask(&self, item_type: DisplayItemIdType) {
        // The Mask effect slot (object_paint_properties.h) exists exactly when
        // PrePaint resolved a CSS mask for this box.
        let has_mask = match self.fragment_data {
            Some(data) => data
                .PaintProperties()
                .is_some_and(|properties| properties.Mask().is_some()),
            None => self.node.applies_mask(),
        };
        if !has_mask {
            return;
        }
        if self
            .node
            .Fragment()
            .expect("mask fragment")
            .paint
            .fieldset
            .is_some()
        {
            (self.painters.paint_fieldset_mask)(self.node, self.context, item_type);
            return;
        }
        self.PaintMaskImages(item_type, None);
    }

    pub fn PaintMaskImages(
        &self,
        item_type: DisplayItemIdType,
        reference_rect: Option<PaintRect>,
    ) {
        let fragment = self.node.Fragment().expect("mask fragment");
        let mut bounds = self.node.mask_layers().first().map(|layer| layer.clip_rect);
        for layer in self.node.mask_layers().iter().skip(1) {
            bounds.as_mut().unwrap().union(layer.clip_rect);
        }
        let mask_box_image = fragment.MaskBoxImage(self.DocumentResources());
        if let Some(mask_box) = mask_box_image.as_ref() {
            let mask_box_bounds = reference_rect.map_or_else(
                || NinePieceImagePainter::Bounds(self.node, mask_box),
                |rect| NinePieceImagePainter::BoundsWithin(rect, mask_box),
            );
            bounds = Some(bounds.map_or(mask_box_bounds, |mut bounds| {
                bounds.union(mask_box_bounds);
                bounds
            }));
        }
        let Some(bounds) = bounds else {
            return;
        };
        if !self.IsVisible(&bounds) {
            return;
        }
        let _drawing = DrawingRecorder::new(self.context, self.node, item_type, bounds);
        // BoxPainterBase::PaintFillLayers reads the mask layers' paint style
        // from the painted fragment (box_painter_base.cc).
        let style = FragmentStyle(fragment);
        let mut mask_layers = self.node.mask_layers().to_vec();
        for layer in &mut mask_layers {
            layer.dynamic_range_limit = *style.GetDynamicRangeLimit();
        }
        ApplyMaskLayerImageAutoDarkModeForStyle(
            style,
            self.DocumentResources()
                .map_or(1.0, |resources| resources.layout_zoom_factor),
            &mut mask_layers,
        );
        // Chromium records only the mask source in the kMask paint phase. Its
        // EffectPaintPropertyNode supplies kDstIn when PaintArtifactCompositor
        // builds the cc mask layer; applying DstIn inside this source record
        // would first intersect the mask with a transparent destination and
        // publish an empty mask layer.
        if !mask_layers.is_empty() {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawMask,
                    phase: PaintPhase::kMask,
                    node_id: fragment.ViewNodeId(),
                    rect: bounds,
                    mask_layers,
                    ..Default::default()
                },
                self.node,
            );
        }
        if let Some(reference_rect) = reference_rect {
            NinePieceImagePainter::PaintMaskBoxWithin(
                self.node,
                self.context,
                PaintPhase::kMask,
                reference_rect,
            );
        } else {
            NinePieceImagePainter::PaintMaskBox(self.node, self.context, PaintPhase::kMask);
        }
    }

    // See PaintFragmentAfterChildren for the source ranges owned by this split.
    fn PaintAfterChildren(&self, paint_info: &PaintInfo<'c, 'o>) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let has_source = fragment.paint.HasSource();
        let text_combine = fragment.paint.IsTextCombine();
        // paint_walk calls this hook only for a node its entry gate found not
        // hidden for paint.
        if (!has_source && !text_combine) || !IsVisibleToPaintNotHidden(fragment) {
            return;
        }
        // Chromium: box_fragment_painter.cc:785-793. Bar and underscore
        // carets are recorded after descendant text.
        let caret_was_painted_before_text_combine = fragment.paint.IsTextCombine()
            && HasTextCombineTransform(self.node, self.fragment_data)
            && self.context.borrow().caret.is_some();
        if has_source
            && paint_info.phase == PaintPhase::kForeground
            && PaintsCaretAfterChildren(
                self.context.borrow().caret_shape,
                caret_was_painted_before_text_combine,
            )
        {
            crate::caret_display_item_client::PaintCaret(self.node, self.context);
        }
        if has_source
            && paint_info.phase == PaintPhase::kForeground
            && PaintsCaretAfterChildren(
                self.context
                    .borrow()
                    .drag_caret
                    .and_then(|state| state.native.map(|native| native.shape)),
                fragment.paint.IsTextCombine()
                    && HasTextCombineTransform(self.node, self.fragment_data),
            )
        {
            crate::caret_display_item_client::PaintDragCaret(self.node, self.context);
        }
        if has_source
            && PaintsSelfOutlineAfterChildren(paint_info.phase)
            && !self.painters.OwnsSVGPaintScope(self.node, fragment.paint.SourceKind())
            && fragment.ViewKind() == FragmentKind::kBox
            && fragment.ViewEstablishesPaintState()
        {
            self.PaintOutline(PaintPhase::kSelfOutlineOnly);
        }
        if text_combine {
            self.PaintTextCombine(paint_info);
        }
        if !has_source {
            return;
        }
        // One read of the source node kind for the post-children hooks.
        let source_kind = fragment.paint.SourceKind();
        if source_kind == NodeKind::kFrameSet {
            (self.painters.paint_frame_set_borders)(self.node, paint_info);
        }
        if matches!(
            paint_info.phase,
            PaintPhase::kDescendantBlockBackgroundsOnly | PaintPhase::kBlockBackground
        ) && self
            .node
            .SourceCursor()
            .and_then(|cursor| cursor.TableCollapsedBorders())
            .is_some()
        {
            // box_fragment_painter.cc PaintBoxDecorationBackground:
            // `box_fragment_.TableCollapsedBorders()` selects
            // TableCollapsedBordersPainter.
            (self.painters.paint_table_collapsed_borders)(self.node, paint_info);
        }
        let scrollbars_paint_as_overlay = fragment
            .OverflowControls()
            .map(|controls| controls.ShouldOverflowControlsPaintAsOverlay());
        let overflow_controls_were_painted_before_contents = scrollbars_paint_as_overlay
            .is_some_and(|should_paint_as_overlay| {
                PaintsOverflowControlsBeforeContents(
                    paint_info.phase,
                    should_paint_as_overlay,
                )
            });
        if fragment.ViewEstablishesPaintState()
            && scrollbars_paint_as_overlay.is_some()
            && !overflow_controls_were_painted_before_contents
        {
            ScrollableAreaPainter::new(self.node, self.context).PaintOverflowControls(paint_info);
        }
        if source_kind == NodeKind::kReplaced && fragment.ViewEstablishesPaintState() {
            self.PaintReplacedSelection(paint_info);
        }
    }

    // Chromium: text_combine_painter.cc:36-107. BoxFragmentPainter invokes
    // this after descendants and self-outline, with the wrapper's scale/skew
    // transform already restored by paint_walk.
    fn PaintTextCombine(&self, paint_info: &PaintInfo<'c, 'o>) {
        let phase = paint_info.phase;
        if matches!(
            phase,
            PaintPhase::kBlockBackground
                | PaintPhase::kForcedColorsModeBackplate
                | PaintPhase::kFloat
                | PaintPhase::kSelfBlockBackgroundOnly
                | PaintPhase::kDescendantBlockBackgroundsOnly
                | PaintPhase::kSelfOutlineOnly
        ) {
            return;
        }
        let mut decoration_painter = TextDecorationPainter::new(
            self.node,
            self.context,
            phase,
            None,
            paint_info.IsPrivacyPreserving(),
        );
        decoration_painter.SetSvgContextPaints(paint_info.GetSvgContextPaints());
        decoration_painter.Begin(TextDecorationPhase::Originating);
        decoration_painter.PaintExceptLineThrough();
        self.PaintTextCombineEmphasis(phase);
        decoration_painter.PaintOnlyLineThrough();
    }

    // Chromium: box_fragment_painter.cc:1966-1999. The retained style owns
    // the used forced-color inputs; Layout owns line-break identity and text
    // rectangles. Paint only groups paragraphs and records their fills.
    fn PaintBackplate(&self) {
        let fragment = self
            .node
            .Fragment()
            .expect("backplate owner has a fragment");
        // box_fragment_painter.cc:1966-1999 reads PhysicalFragment().Style().
        let style = FragmentStyle(fragment);
        if style.ForcedColorAdjust() != ::style_values::EForcedColorAdjust::kAuto
            || !StyleIsVisible(style)
        {
            return;
        }
        let backplates = BuildBackplates(self.node);
        let Some(mut visual_rect) = backplates.first().copied() else {
            return;
        };
        for rect in backplates.iter().copied().skip(1) {
            visual_rect.union(rect);
        }
        if DrawingRecorder::UseCachedDrawingIfPossible(
            self.context,
            self.node,
            DisplayItemIdType::kForcedColorsModeBackplate,
        ) {
            return;
        }
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::kForcedColorsModeBackplate,
            visual_rect.enclosing(),
        );
        // `style.VisitedDependentColor(GetCSSPropertyInternalForcedBackgroundColor())`;
        // the internal property has no visited counterpart.
        let color = InvertColorIfNeededForFragment(
            fragment,
            StyleResolvedColor(style, style.InternalForcedBackgroundColor()),
            ElementRole::kBackground,
        );
        for rect in backplates {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase: PaintPhase::kForcedColorsModeBackplate,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color,
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    // Chromium gap/column decoration recording: box_fragment_painter.cc:1571-1641.
    fn PaintColumnRules(&self, phase: PaintPhase) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let Some(column_rules) = fragment.ColumnRules() else {
            return;
        };
        if column_rules.rules.is_empty() {
            return;
        }
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::kColumnRules,
            DecorationVisualRectFor(self.node, self.fragment_data),
        );
        for rule in &column_rules.rules {
            let mut rect = PaintRect {
                x: self.PaintOffset().x + rule.offset.x,
                y: self.PaintOffset().y + rule.offset.y,
                width: rule.size.width,
                height: rule.size.height,
            };
            rect = self.PixelSnappedRect(&rect);
            if !self.IsVisible(&rect) {
                continue;
            }
            let color =
                InvertColorIfNeededForFragment(fragment, rule.color, ElementRole::kBackground);
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color,
                    line_style: rule.line_style,
                    stroke_width: rule.stroke_width,
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    // Chromium: gap_decorations_painter.cc:222-527 and
    // box_fragment_painter.cc:1571-1641. Layout resolves intersection pairs,
    // insets, writing mode and rule-overlap ordering; Paint owns snapping,
    // culling, dark-mode color adjustment and display-item recording.
    fn PaintGapRules(&self, phase: PaintPhase) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let Some(gap_rules) = fragment.GapRules() else {
            return;
        };
        if DrawingRecorder::UseCachedDrawingIfPossible(
            self.context,
            self.node,
            DisplayItemIdType::kColumnRules,
        ) {
            return;
        }
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::kColumnRules,
            DecorationVisualRectFor(self.node, self.fragment_data),
        );
        for rule in &gap_rules.rules {
            let rect = self.PixelSnappedRect(&PaintRect {
                x: self.PaintOffset().x + rule.offset.x,
                y: self.PaintOffset().y + rule.offset.y,
                width: rule.size.width,
                height: rule.size.height,
            });
            if !self.IsVisible(&rect) {
                continue;
            }
            DrawBoxSide(
                self.node,
                self.context,
                phase,
                rect,
                rule.side,
                rule.color,
                rule.line_style,
            );
        }
    }

    fn PaintTablePartBackground(&self, paint_info: &PaintInfo<'c, 'o>) {
        let phase = paint_info.phase;
        fn collect_cells<'n, 'f>(
            parent: PaintObject<'n, 'f>,
            cells: &mut Vec<PaintObject<'n, 'f>>,
        ) {
            for child in parent.Children() {
                if child
                    .Fragment()
                    .expect("paint tree node has a fragment")
                    .paint
                    .Display()
                    == Display::kTableCell
                {
                    cells.push(child);
                } else {
                    collect_cells(child, cells);
                }
            }
        }
        let mut cells = Vec::new();
        collect_cells(self.node, &mut cells);
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let style = FragmentStyle(fragment);
        let background_images = style_values::Backgrounds(style);
        let (background_color, paints_background_images) =
            BackgroundForPaintingForStyle(fragment, style, fragment.AutoDarkModePaused());
        let background_images = if paints_background_images {
            background_images.as_slice()
        } else {
            &[]
        };
        if background_color.alpha <= 0.0 && background_images.is_empty() {
            return;
        }
        let has_blended_layer = background_images
            .iter()
            .any(|layer| layer.blend_mode != PaintBlendMode::kNormal);
        for cell in cells {
            let cell_fragment = cell
                .Fragment()
                .expect("paint tree node has a fragment");
            if !cell_fragment.paint.HasSource() || !StyleIsVisible(FragmentStyle(cell_fragment)) {
                continue;
            }
            // The cell's LOCAL paint offset (FragmentPaintOffset).
            let cell_offset = FragmentPaintOffset(cell, cell.FragmentData());
            let clip = PaintRect {
                x: cell_offset.x,
                y: cell_offset.y,
                width: cell_fragment.ViewSize().width,
                height: cell_fragment.ViewSize().height,
            };
            if !self.IsVisible(&clip) {
                continue;
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kClipRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: clip,
                    ..Default::default()
                },
                self.node,
            );
            if has_blended_layer {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSaveLayerBlend,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        blend_mode: PaintBlendMode::kNormal,
                        ..Default::default()
                    },
                    self.node,
                );
            }
            if background_color.alpha > 0.0 {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: clip,
                        color: background_color,
                        ..Default::default()
                    },
                    self.node,
                );
            }
            for layer in background_images.iter().rev() {
                self.PaintBackgroundImage(layer, paint_info, true, None);
            }
            if has_blended_layer {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    // Chromium: core/paint/box_fragment_painter.cc:1645-1743.
    // InlineBoxFragmentPainter delegates the same CSS decoration sequence to
    // this box painter, while fieldsets retain their specialized owner.
    pub fn PaintCssBoxDecoration(
        &self,
        paint_info: &PaintInfo<'c, 'o>,
        decoration_data: &BoxDecorationData,
    ) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let phase = paint_info.phase;
        let bleed_avoidance = decoration_data.GetBackgroundBleedAvoidance(self.node, paint_info);

        if decoration_data.ShouldPaintShadow() {
            self.PaintBoxShadows(phase, false);
        }

        let clips_for_bleed = BleedAvoidanceIsClipping(bleed_avoidance);
        if clips_for_bleed {
            let border_radii = BackgroundRadii(self.node, BackgroundBox::kBorderBox, self.painters);
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kClipRoundedRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: self.PixelSnappedRect(&BackgroundBoxRect(
                        self.node,
                        self.fragment_data,
                        self.painters,
                        BackgroundBox::kBorderBox,
                    )),
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &border_radii,
                    ),
                    corner_radii: border_radii,
                    ..Default::default()
                },
                self.node,
            );
            if bleed_avoidance == BackgroundBleedAvoidance::kBackgroundBleedClipLayer {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSaveLayerBlend,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        blend_mode: PaintBlendMode::kNormal,
                        ..Default::default()
                    },
                    self.node,
                );
            }
        }

        // box_fragment_painter.cc:1681-1697: ThemePainter::Paint returns
        // false when the theme painted the control; the CSS background and
        // the theme decorations paint only otherwise.
        let has_appearance = decoration_data.HasAppearance();
        let mut theme_painted =
            has_appearance && !(self.painters.paint_theme)(self.node, paint_info);
        if !theme_painted {
            if matches!(
                fragment.paint.Display(),
                Display::kTableSection
                    | Display::kTableHeaderGroup
                    | Display::kTableFooterGroup
                    | Display::kTableRow
            ) {
                self.PaintTablePartBackground(paint_info);
            } else if decoration_data.ShouldPaintBackground() {
                self.PaintBackground(paint_info, bleed_avoidance);
            }
            if has_appearance {
                (self.painters.paint_theme_decorations)(self.node, paint_info);
            }
        }
        if decoration_data.ShouldPaintShadow() {
            self.PaintBoxShadows(phase, true);
        }
        // box_fragment_painter.cc:1719-1739: the theme tells whether the CSS
        // border paints too.
        if decoration_data.ShouldPaintBorder() {
            if !theme_painted {
                theme_painted = has_appearance
                    && !(self.painters.paint_theme_border_only)(self.node, paint_info);
            }
            if !theme_painted {
                self.PaintBorder(phase, bleed_avoidance);
            }
        }

        if clips_for_bleed {
            if bleed_avoidance == BackgroundBleedAvoidance::kBackgroundBleedClipLayer {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    // cpp: paint/box_painter_base.cc:168-568
    pub fn PaintBoxShadows(&self, phase: PaintPhase, inset: bool) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let style = FragmentStyle(fragment);
        let decoration_rect = DecorationRect(self.node, self.fragment_data, self.painters);
        let decoration_box = self.PixelSnappedRect(&decoration_rect);
        let outer_size = Size {
            width: decoration_box.width,
            height: decoration_box.height,
        };
        // BoxPainterBase::PaintInsetBoxShadowWithBorderRect paints into the
        // pixel-snapped inner border shape.  Using the outer decoration box
        // makes the shadow cover the border and leaves the real inner edge
        // unshadowed (most visible for `inset 0 1px 0 ...`).
        let border_inset = inset
            .then(|| crate::contoured_border_geometry::IncludedBorderEdges(fragment))
            .unwrap_or_default();
        let radii = ResolveCornerRadiiForStyle(
            style,
            &fragment.BorderSides(),
            outer_size,
            border_inset,
        );
        // BoxPainterBase::PaintNormalBoxShadow / PaintInsetBoxShadow iterate
        // `style.BoxShadow()->Shadows()` in reverse (box_painter_base.cc).
        for shadow in StyleBoxShadows(FragmentStyle(fragment)).rev() {
            if shadow.inset != inset || shadow.color.alpha <= 0.0 {
                continue;
            }
            if !shadow.offset.x.is_finite()
                || !shadow.offset.y.is_finite()
                || !shadow.blur_radius.is_finite()
                || shadow.blur_radius < 0.0
                || !shadow.spread.is_finite()
            {
                panic!("box shadow geometry is invalid");
            }
            if shadow.offset.x == 0.0
                && shadow.offset.y == 0.0
                && shadow.blur_radius == 0.0
                && shadow.spread == 0.0
            {
                continue;
            }
            let mut box_rect = PaintRect {
                x: decoration_box.x + border_inset.left,
                y: decoration_box.y + border_inset.top,
                width: (decoration_box.width - border_inset.left - border_inset.right).max(0.0),
                height: (decoration_box.height - border_inset.top - border_inset.bottom).max(0.0),
            };
            let bounds;
            if !inset {
                if box_rect.width + 2.0 * shadow.spread <= 0.0
                    || box_rect.height + 2.0 * shadow.spread <= 0.0
                {
                    continue;
                }
                let outset = shadow.spread.max(0.0) + 1.5 * shadow.blur_radius;
                bounds = PaintRect {
                    x: box_rect.x + shadow.offset.x - outset,
                    y: box_rect.y + shadow.offset.y - outset,
                    width: box_rect.width + 2.0 * outset,
                    height: box_rect.height + 2.0 * outset,
                };
            } else {
                let sides = &fragment.BorderSides();
                if !sides.left {
                    let amount = shadow.offset.x.max(0.0) + shadow.blur_radius;
                    box_rect.x -= amount;
                    box_rect.width += amount;
                }
                if !sides.top {
                    let amount = shadow.offset.y.max(0.0) + shadow.blur_radius;
                    box_rect.y -= amount;
                    box_rect.height += amount;
                }
                if !sides.right {
                    box_rect.width -= shadow.offset.x.min(0.0) - shadow.blur_radius;
                }
                if !sides.bottom {
                    box_rect.height -= shadow.offset.y.min(0.0) - shadow.blur_radius;
                }
                bounds = box_rect;
            }
            if !self.IsVisible(&bounds) {
                continue;
            }
            let clips_fragment_sides = !inset && !fragment.BorderSides().HasAllSides();
            if clips_fragment_sides {
                let blur_and_spread = (1.5 * shadow.blur_radius).ceil() + shadow.spread;
                let sides = &fragment.BorderSides();
                let left = if sides.left {
                    blur_and_spread - shadow.offset.x
                } else {
                    0.0
                };
                let top = if sides.top {
                    blur_and_spread - shadow.offset.y
                } else {
                    0.0
                };
                let right = if sides.right {
                    blur_and_spread + shadow.offset.x
                } else {
                    0.0
                };
                let bottom = if sides.bottom {
                    blur_and_spread + shadow.offset.y
                } else {
                    0.0
                };
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSave,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kClipRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: PaintRect {
                            x: decoration_box.x - left,
                            y: decoration_box.y - top,
                            width: decoration_box.width + left + right,
                            height: decoration_box.height + top + bottom,
                        },
                        ..Default::default()
                    },
                    self.node,
                );
            }
            let shadow_radii = if inset {
                radii
            } else {
                crate::contoured_border_geometry::ExpandCornerRadiiUniform(
                    radii,
                    shadow.spread,
                    Size {
                        width: (box_rect.width + 2.0 * shadow.spread).max(0.0),
                        height: (box_rect.height + 2.0 * shadow.spread).max(0.0),
                    },
                )
            };
            let shadow_color =
                InvertColorIfNeededForFragment(fragment, shadow.color, ElementRole::kBackground);
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawBoxShadow,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: box_rect,
                    color: shadow_color,
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &shadow_radii,
                    ),
                    // Outer shadow spread changes the casting shape's radii,
                    // while the excluded border-box hole retains the original
                    // radii. One shared value makes either the outer corners
                    // or the hole wrong whenever spread is nonzero.
                    corner_radii: shadow_radii,
                    inner_corner_radii: radii,
                    shadow_offset: shadow.offset,
                    blur_radius: shadow.blur_radius,
                    spread: shadow.spread,
                    inset: shadow.inset,
                    is_shadow: true,
                    // box_painter_base.cc PaintNormalBoxShadow:
                    // style.VisitedDependentColor(BackgroundColor).IsOpaque().
                    shadow_has_opaque_background: StyleVisitedColor(
                        FragmentStyle(fragment),
                        ColorLonghand::kBackgroundColor,
                    )
                    .alpha
                        >= 1.0,
                    ..Default::default()
                },
                self.node,
            );
            if clips_fragment_sides {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
        }
    }

    // cpp: paint/box_painter_base.cc:58-84,579-692,1152-1561
    // Chromium: box_fragment_painter.cc:1771-1803.
    pub fn PaintBackground(
        &self,
        paint_info: &PaintInfo<'c, 'o>,
        bleed_avoidance: BackgroundBleedAvoidance,
    ) {
        let phase = paint_info.phase;
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        if fragment.paint.BackgroundTransfersToView()
            || fragment.paint.BackgroundIsKnownToBeObscured()
        {
            return;
        }
        let Some(style) = BackgroundStyleForPainting(self.node, fragment) else {
            return;
        };
        let background_images = style_values::Backgrounds(style);
        let (background_color, paints_background_images) =
            BackgroundForPaintingForStyle(fragment, style, fragment.AutoDarkModePaused());
        let background_images = if paints_background_images {
            background_images.as_slice()
        } else {
            &[]
        };
        let has_blended_layer = background_images
            .iter()
            .any(|layer| layer.blend_mode != PaintBlendMode::kNormal);
        let border_box = BackgroundBoxRect(self.node, self.fragment_data, self.painters, BackgroundBox::kBorderBox);
        let border_radii = BackgroundRadii(self.node, BackgroundBox::kBorderBox, self.painters);
        let clips_for_bleed = BleedAvoidanceIsClipping(bleed_avoidance);
        let opens_outer_background_group = has_blended_layer;
        let has_outer_background_group = opens_outer_background_group || clips_for_bleed;
        // Blink paints the color and the bottom FillLayer image in one source
        // layer before applying the text mask.  Keeping them together is
        // observable at antialiased mask edges: masking each separately and
        // then compositing would apply the coverage twice.
        let special_color_image_layer = IsSpecialBackgroundClip(style_values::BottomBackgroundClip(style))
            && background_color.alpha > 0.0
            && background_images.iter().any(|layer| {
                layer.paints_background_color && self.CanPaintBackgroundImage(layer, paint_info)
            });
        let mut shares_bottom_layer_clip = false;
        let mut shared_clip_has_layer = false;
        if opens_outer_background_group {
            if border_radii.HasRadius() {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSave,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kClipRoundedRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: self.PixelSnappedRect(&border_box),
                        corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &border_radii,
                        ),
                        corner_radii: border_radii,
                        ..Default::default()
                    },
                    self.node,
                );
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayerBlend,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    blend_mode: PaintBlendMode::kNormal,
                    ..Default::default()
                },
                self.node,
            );
        }
        if background_color.alpha > 0.0
            && IsSpecialBackgroundClip(style_values::BottomBackgroundClip(style))
            && !special_color_image_layer
        {
            self.PaintSpecialClippedColor(background_color, style_values::BottomBackgroundClip(style), phase);
        } else if background_color.alpha > 0.0 {
            let bleed_inset = (bleed_avoidance
                == BackgroundBleedAvoidance::kBackgroundBleedShrinkBackground)
                .then(|| BackgroundBleedInset(self.node, self.painters))
                .flatten();
            let clips_background_stack_for_border =
                bleed_inset.is_some() && !background_images.is_empty();
            let shrink_for_border = style_values::BottomBackgroundClip(style) == BackgroundBox::kBorderBox
                && bleed_inset.is_some()
                && !clips_background_stack_for_border;
            let radii = if shrink_for_border {
                ResolveCornerRadiiForStyle(
                    style,
                    &fragment.BorderSides(),
                    Size {
                        width: border_box.width,
                        height: border_box.height,
                    },
                    bleed_inset.expect("shrink for border requires bleed inset"),
                )
            } else {
                BackgroundRadii(self.node, style_values::BottomBackgroundClip(style), self.painters)
            };
            let mut unsnapped_rect = self.PixelSnappedRect(&BackgroundBoxRect(
                self.node,
                self.fragment_data,
                self.painters,
                style_values::BottomBackgroundClip(style),
            ));
            if shrink_for_border {
                let inset = bleed_inset.expect("shrink for border requires bleed inset");
                unsnapped_rect.x += inset.left;
                unsnapped_rect.y += inset.top;
                unsnapped_rect.width = (unsnapped_rect.width - inset.left - inset.right).max(0.0);
                unsnapped_rect.height = (unsnapped_rect.height - inset.top - inset.bottom).max(0.0);
            }
            let rect = unsnapped_rect;
            if self.IsVisible(&rect) {
                shares_bottom_layer_clip = !has_outer_background_group
                    && radii.HasRadius()
                    && !background_images.is_empty()
                    && background_images.last().unwrap().clip == style_values::BottomBackgroundClip(style);
                if shares_bottom_layer_clip {
                    let mut clip_rect = rect;
                    let mut clip_radii = radii;
                    if clips_background_stack_for_border {
                        let inset = bleed_inset.expect("clip for border requires bleed inset");
                        clip_rect.x += inset.left;
                        clip_rect.y += inset.top;
                        clip_rect.width = (clip_rect.width - inset.left - inset.right).max(0.0);
                        clip_rect.height = (clip_rect.height - inset.top - inset.bottom).max(0.0);
                        clip_radii = ResolveCornerRadiiForStyle(
                            style,
                            &fragment.BorderSides(),
                            Size {
                                width: border_box.width,
                                height: border_box.height,
                            },
                            inset,
                        );
                    }
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kSave,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            ..Default::default()
                        },
                        self.node,
                    );
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kClipRoundedRect,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            rect: clip_rect,
                            corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                                &clip_radii,
                            ),
                            corner_radii: clip_radii,
                            ..Default::default()
                        },
                        self.node,
                    );
                    if !clips_background_stack_for_border {
                        self.context.borrow_mut().Append(
                            DisplayItem {
                                r#type: DisplayItemType::kSaveLayerBlend,
                                phase,
                                node_id: fragment.ViewNodeId(),
                                blend_mode: PaintBlendMode::kNormal,
                                ..Default::default()
                            },
                            self.node,
                        );
                        shared_clip_has_layer = true;
                    }
                }
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: if radii.HasRadius()
                            && !shares_bottom_layer_clip
                            && !has_outer_background_group
                        {
                            DisplayItemType::kDrawRoundedRect
                        } else {
                            DisplayItemType::kDrawRect
                        },
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect,
                        color: background_color,
                        corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &radii,
                        ),
                        corner_radii: radii,
                        ..Default::default()
                    },
                    self.node,
                );
            }
        }
        let mut bottom_layer = true;
        for layer in background_images.iter().rev() {
            let outer_group_clips_layer =
                has_outer_background_group && layer.clip == BackgroundBox::kBorderBox;
            self.PaintBackgroundImage(
                layer,
                paint_info,
                outer_group_clips_layer || (shares_bottom_layer_clip && bottom_layer),
                (special_color_image_layer && layer.paints_background_color)
                    .then_some(background_color),
            );
            if shares_bottom_layer_clip && bottom_layer {
                if shared_clip_has_layer {
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kRestore,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            ..Default::default()
                        },
                        self.node,
                    );
                }
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            bottom_layer = false;
        }
        if opens_outer_background_group {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
            if border_radii.HasRadius() {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
        }
    }

    /// BoxFragmentPainter::PaintCompositeBackgroundAttachmentFixed.  The
    /// drawing geometry is viewport-sized in the LayoutView transform; the
    /// element's background-clip is supplied by the independent property node
    /// built in PrePaint.
    fn PaintCompositedFixedBackground(&self, paint_info: &PaintInfo<'c, 'o>) {
        let phase = paint_info.phase;
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let properties = self
            .node
            .fixed_background_properties()
            .expect("composited fixed background properties");
        let resources = self.DocumentResources()
            .expect("fixed background resources");
        let viewport = resources.viewport.expect("fixed background viewport");
        let zoom = resources.layout_zoom_factor.max(f64::MIN_POSITIVE);
        let rect = PaintRect {
            x: 0.0,
            y: 0.0,
            width: viewport.size.width as f64 * zoom,
            height: viewport.size.height as f64 * zoom,
        };
        if rect.width <= 0.0 || rect.height <= 0.0 {
            return;
        }
        let _properties =
            paint_artifact::ScopedPaintChunkProperties::state(self.context, properties);
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::kFixedAttachmentBackground,
            rect,
        );
        let style = FragmentStyle(fragment);
        let background_images = style_values::Backgrounds(style);
        let (background_color, paints_background_images) =
            BackgroundForPaintingForStyle(fragment, style, fragment.AutoDarkModePaused());
        if !paints_background_images {
            if background_color.alpha > 0.0 {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect,
                        color: background_color,
                        ..Default::default()
                    },
                    self.node,
                );
            }
            return;
        }
        let layer = background_images
            .first()
            .expect("composited fixed background image layer");
        let isolates_layer = layer.blend_mode != PaintBlendMode::kNormal;
        if isolates_layer {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayerBlend,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    blend_mode: PaintBlendMode::kNormal,
                    ..Default::default()
                },
                self.node,
            );
        }
        if background_color.alpha > 0.0 {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color: background_color,
                    ..Default::default()
                },
                self.node,
            );
        }
        self.PaintBackgroundImageSourceWithGeometry(
            layer,
            paint_info,
            true,
            false,
            style,
            fragment.paint.EffectiveZoom(),
            Some((rect, rect)),
            true,
        );
        if isolates_layer {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    /// ViewPainter::PaintRootGroup. The base backdrop is a drawing owned by
    /// the LayoutView's scrolling contents state, not a CSS canvas background.
    /// Keeping it in the paint artifact lets PaintArtifactCompositor upcast
    /// descendant content (including transformed SVG) into the root group,
    /// preserving Chromium's device-space raster origin.
    #[allow(dead_code)]
    fn PaintRootGroup(&self, phase: PaintPhase) {
        self.PaintRootGroupWithRect(phase, &std::cell::OnceCell::new());
    }

    /// The DisplayItemClient of the LayoutView's contents-space background
    /// records, with its id. Source: view_painter.cc:137-147: in the
    /// contents-space pass ViewPainter records the root backdrop, the root
    /// element group and the background hit-test data under
    /// PaintLayerScrollableArea::GetScrollingBackgroundDisplayItemClient(),
    /// the client BoxPaintInvalidator::InvalidateBackground invalidates when
    /// the document rect changes (box_paint_invalidator.cc:351-372,385-397).
    /// Rechrom's ViewPainter records the view background in contents space
    /// whenever the view has a scrollable area (prepaint
    /// ViewBackgroundPaintsInContentsSpace); a view without one keeps the
    /// LayoutView client, as Chromium's border-box pass does.
    fn ViewContentsBackgroundClient(&self) -> (u64, crate::paint_chunker::DisplayItemClientInfo) {
        let fragment = self
            .node
            .Fragment()
            .expect("root paint tree node has a fragment");
        let scrolling = fragment.ViewScrollContainer().and_then(|scroll| {
            let client =
                crate::paint_chunker::DisplayItemClientInfo::from_scrolling_background(fragment)?;
            Some((scroll.scrolling_background_client_id, client))
        });
        match scrolling {
            Some((client_id, client)) => {
                self.context.borrow_mut().RegisterAuxiliaryClient(
                    client_id,
                    fragment.paint.DisplayItemClientOwnerNodeId(),
                    || {
                        std::sync::Arc::from(format!(
                            "{} scrolling background",
                            fragment.paint.DisplayItemClientDebugName()
                        ))
                    },
                );
                (client_id, client)
            }
            None => (
                fragment.paint.DisplayItemClientId(),
                crate::paint_chunker::DisplayItemClientInfo::from_fragment(fragment),
            ),
        }
    }

    /// PaintRootGroup with ViewPainter's pixel-snapped background rect
    /// (view_painter.cc:34-73,152) computed at most once per
    /// PaintBoxDecorationBackground and shared with the canvas record.
    fn PaintRootGroupWithRect(
        &self,
        phase: PaintPhase,
        view_background_rect: &std::cell::OnceCell<Option<PaintRect>>,
    ) {
        let fragment = self
            .node
            .Fragment()
            .expect("root paint tree node has a fragment");
        if !fragment.paint.IsLayoutView() {
            return;
        }
        let Some(base_background_color) = BaseBackgroundColor(fragment, self.DocumentResources()) else {
            return;
        };
        let Some(rect) = *view_background_rect.get_or_init(|| ViewBackgroundRect(self.node, self.fragment_data, true))
        else {
            return;
        };
        if rect.width <= 0.0 || rect.height <= 0.0 || !self.IsVisible(&rect) {
            return;
        }
        // view_painter.cc:137-147,200-202: the root group of the contents-space
        // pass is recorded under the scrolling background client.
        let (client_id, client) = self.ViewContentsBackgroundClient();
        let id = CanvasBackgroundDisplayItemIdForClient(
            self.node,
            client_id,
            DisplayItemIdType::kDocumentRootBackdrop,
            0,
        );
        let _properties = paint_artifact::ScopedPaintChunkProperties::with_client(
            self.context,
            FragmentContentsProperties(self.node, self.fragment_data),
            id,
            client,
        );
        // Source: view_painter.cc:60-70. The root backdrop is a cached
        // DrawingDisplayItem of the background client, recorded only when the
        // client was invalidated.
        if self
            .context
            .borrow_mut()
            .UseCachedDrawingWithClient(id, client, None)
        {
            return;
        }
        let _drawing = DrawingRecorder::with_client(self.context, self.node, id, client, rect);
        let color = InvertColorIfNeededForFragment(
            fragment,
            base_background_color,
            ElementRole::kBackground,
        );
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawRect,
                phase,
                node_id: fragment.ViewNodeId(),
                rect,
                color,
                source_overwrite: self.DocumentResources()
                    .is_some_and(|resources| resources.should_clear_document_background),
                ..Default::default()
            },
            self.node,
        );
    }

    /// ViewPainter::PaintRootElementGroup for a kPageContainer. The `@page`
    /// style covers the complete page, while background image positioning
    /// uses the page-border child and the document root's stitched size.
    fn PaintPageContainerBackground(&self, paint_info: &PaintInfo<'c, 'o>) {
        let phase = paint_info.phase;
        let fragment = self
            .node
            .Fragment()
            .expect("page container paint tree node has a fragment");
        let Some(page_geometry) = fragment.PageContainerBackgroundGeometry() else {
            return;
        };
        if ShouldForceWhiteBackgroundForPrintEconomy(fragment) {
            return;
        }
        let rect = self.PixelSnappedRect(&PaintRect {
            x: self.PaintOffset().x,
            y: self.PaintOffset().y,
            width: fragment.ViewSize().width,
            height: fragment.ViewSize().height,
        });
        if rect.width <= 0.0 || rect.height <= 0.0 || !self.IsVisible(&rect) {
            return;
        }
        let style = FragmentStyle(fragment);
        let background_images = style_values::Backgrounds(style);
        let (background_color, paints_background_images) =
            BackgroundForPaintingForStyle(fragment, style, fragment.AutoDarkModePaused());
        let background_images = if paints_background_images {
            background_images.as_slice()
        } else {
            &[]
        };
        let base_background_color = BaseBackgroundColor(fragment, self.DocumentResources());
        let background_renderable = page_geometry.positioning_size.width > 0.0
            && page_geometry.positioning_size.height > 0.0;
        if !background_renderable && base_background_color.is_none() {
            return;
        }
        if base_background_color.is_none()
            && background_color.alpha <= 0.0
            && background_images.is_empty()
        {
            return;
        }
        let id = CanvasBackgroundDisplayItemId(self.node, DisplayItemIdType::kDocumentBackground, 0);
        let client = crate::paint_chunker::DisplayItemClientInfo::from_fragment(fragment);
        let _drawing = DrawingRecorder::with_client(self.context, self.node, id, client, rect);

        if let Some(base_background_color) = base_background_color {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color: InvertColorIfNeededForFragment(
                        fragment,
                        base_background_color,
                        ElementRole::kBackground,
                    ),
                    source_overwrite: self.DocumentResources()
                        .is_some_and(|resources| resources.should_clear_document_background),
                    ..Default::default()
                },
                self.node,
            );
        }
        if !background_renderable {
            return;
        }
        let isolates_layers = background_images
            .iter()
            .any(|layer| layer.blend_mode != PaintBlendMode::kNormal);
        if isolates_layers {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayerBlend,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    blend_mode: PaintBlendMode::kNormal,
                    ..Default::default()
                },
                self.node,
            );
        }
        if background_color.alpha > 0.0 {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color: background_color,
                    ..Default::default()
                },
                self.node,
            );
        }
        for layer in background_images.iter().rev() {
            if layer.shader.is_none() && layer.resource_id == 0 {
                continue;
            }
            let positioning = if EffectiveBackgroundAttachment(self.node, layer)
                == BackgroundAttachment::kFixed
            {
                FixedBackgroundPositioningArea(self.node)
                    .unwrap_or_else(|| BackgroundPositioningBoxRect(self.node, self.fragment_data, self.painters, layer.origin))
            } else {
                BackgroundPositioningBoxRect(self.node, self.fragment_data, self.painters, layer.origin)
            };
            self.PaintBackgroundImageSourceWithGeometry(
                layer,
                paint_info,
                true,
                false,
                style,
                fragment.paint.EffectiveZoom(),
                Some((positioning, rect)),
                true,
            );
        }
        if isolates_layers {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    /// ViewPainter::PaintRootElementGroup. Layout has already selected either
    /// the document element or first body background. CSS background-clip and
    /// border radii do not constrain the canvas; positioning still uses the
    /// root element box, while the paint area covers at least the viewport and
    /// (for scrolling layers) the complete scrollable contents.
    #[allow(dead_code)]
    fn PaintCanvasBackground(&self, paint_info: &PaintInfo<'c, 'o>) {
        let Some(canvas) = CanvasBackground(self.node) else {
            return;
        };
        let background_state = CanvasBackgroundPaintStateFor(self.node, self.fragment_data, &canvas);
        let contents = FragmentContentsProperties(self.node, self.fragment_data);
        let paints_separate_backdrop = !background_state.same_nodes(&contents);
        let paints_separate_effect = !background_state
            .effect
            .lifecycle
            .same_node(&contents.effect.lifecycle);
        self.PaintCanvasBackgroundWithState(
            paint_info,
            &canvas,
            &std::cell::OnceCell::new(),
            background_state,
            paints_separate_backdrop,
            paints_separate_effect,
        );
    }

    /// `canvas` is the live canvas selection read once by the caller;
    /// `view_background_rect` memoizes the scrolling-contents view rect it
    /// shares with PaintRootGroup.
    fn PaintCanvasBackgroundWithState(
        &self,
        paint_info: &PaintInfo<'c, 'o>,
        canvas: &CanvasBackgroundPaintView<'_>,
        view_background_rect: &std::cell::OnceCell<Option<PaintRect>>,
        background_state: PropertyTreeState,
        paints_separate_backdrop: bool,
        paints_separate_effect: bool,
    ) {
        let phase = paint_info.phase;
        let fragment = self
            .node
            .Fragment()
            .expect("root paint tree node has a fragment");
        let style: &ComputedStyle = canvas.style;
        if ShouldForceWhiteBackgroundForPrintEconomyForStyle(fragment, style) {
            return;
        }
        let background_images = style_values::Backgrounds(style);
        let (background_color, paints_background_images) =
            BackgroundForPaintingForStyle(fragment, style, fragment.AutoDarkModePaused());
        let background_images = if paints_background_images {
            background_images.as_slice()
        } else {
            &[]
        };
        let has_fixed = background_images.iter().any(|layer| {
            (layer.shader.is_some() || layer.resource_id != 0)
                && EffectiveBackgroundAttachment(self.node, layer) == BackgroundAttachment::kFixed
        });
        let has_scrolling = background_images.iter().any(|layer| {
            (layer.shader.is_some() || layer.resource_id != 0)
                && EffectiveBackgroundAttachment(self.node, layer) != BackgroundAttachment::kFixed
        });
        if !(has_fixed && has_scrolling) {
            self.PaintCanvasBackgroundInOnePropertyState(
                paint_info,
                canvas,
                view_background_rect,
                has_fixed,
                background_state,
                paints_separate_backdrop,
                paints_separate_effect,
            );
            return;
        }

        // A mixed canvas cannot be represented by one PaintRecord: fixed
        // layers use the LayoutView border-box transform, while scroll/local
        // layers use ContentsProperties and its ScrollTranslation. Keep CSS
        // bottom-to-top order by assigning every layer its own stable record.
        let isolates_layers = background_images
            .iter()
            .any(|layer| layer.blend_mode != PaintBlendMode::kNormal);
        let group_effect = (isolates_layers && !paints_separate_effect).then(|| {
            let id = self.context.borrow_mut().AllocatePropertyId();
            Arc::new(CanvasBackgroundEffect(
                id,
                &background_state,
                background_state.clip.clone(),
                background_state.effect.clone(),
                PaintBlendMode::kNormal,
                true,
            ))
        });
        let scrolling_rect = ViewBackgroundRectInState(
            self.node, self.fragment_data,
            *view_background_rect.get_or_init(|| ViewBackgroundRect(self.node, self.fragment_data, true)),
            &background_state,
        )
        .expect("root canvas background must have a scrolling paint rectangle");
        if scrolling_rect.width > 0.0
            && scrolling_rect.height > 0.0
            && self.IsVisible(&scrolling_rect)
            && CanvasBackgroundMarksFirstPaint(fragment, self.DocumentResources(), background_color)
        {
            self.context.borrow_mut().SetFirstPainted();
        }
        let canvas_color = if paints_separate_backdrop {
            background_color
        } else {
            CompositeColor(
                BaseBackgroundColor(fragment, self.DocumentResources()).unwrap_or_default(),
                background_color,
            )
        };
        if canvas_color.alpha > 0.0 {
            let properties = if let Some(group_effect) = &group_effect {
                let mut state = background_state.clone();
                state.effect = group_effect.clone();
                paint_artifact::ScopedPaintChunkProperties::state(self.context, state)
            } else {
                paint_artifact::ScopedPaintChunkProperties::state(
                    self.context,
                    background_state.clone(),
                )
            };
            let _drawing = DrawingRecorder::with_client(
                self.context,
                self.node,
                CanvasBackgroundDisplayItemId(self.node, DisplayItemIdType::kDocumentBackground, 0),
                crate::paint_chunker::DisplayItemClientInfo::from_fragment(fragment),
                scrolling_rect,
            );
            if scrolling_rect.width > 0.0
                && scrolling_rect.height > 0.0
                && self.IsVisible(&scrolling_rect)
            {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: scrolling_rect,
                        color: canvas_color,
                        source_overwrite: !paints_separate_backdrop
                            && ShouldClearCanvas(fragment, self.DocumentResources()),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            drop(_drawing);
            drop(properties);
        }
        for (layer_index, layer) in background_images.iter().enumerate().rev() {
            if layer.shader.is_none() && layer.resource_id == 0 {
                continue;
            }
            let attachment = EffectiveBackgroundAttachment(self.node, layer);
            let fixed = attachment == BackgroundAttachment::kFixed;
            let mut base_state = background_state.clone();
            if fixed {
                base_state.transform = FragmentLocalBorderBoxTransform(self.node, self.fragment_data);
            }
            let view_rect = if fixed {
                ViewBackgroundRect(self.node, self.fragment_data, false)
            } else {
                *view_background_rect.get_or_init(|| ViewBackgroundRect(self.node, self.fragment_data, true))
            };
            let rect = ViewBackgroundRectInState(self.node, self.fragment_data, view_rect, &base_state)
                .expect("root canvas background layer must have a paint rectangle");
            if rect.width <= 0.0 || rect.height <= 0.0 || !self.IsVisible(&rect) {
                continue;
            }
            let positioning = if fixed {
                FixedBackgroundPositioningArea(self.node).unwrap_or_else(|| {
                    CanvasBackgroundPositioningBoxRectInStateFor(
                        self.node,
                        self.fragment_data,
                        canvas,
                        layer.origin,
                        &base_state,
                        rect,
                    )
                })
            } else {
                CanvasBackgroundPositioningBoxRectInStateFor(
                    self.node,
                    self.fragment_data,
                    canvas,
                    layer.origin,
                    &base_state,
                    rect,
                )
            };
            let layer_effect = group_effect.as_ref().map(|group_effect| {
                if layer.blend_mode == PaintBlendMode::kNormal {
                    group_effect.clone()
                } else {
                    let id = self.context.borrow_mut().AllocatePropertyId();
                    Arc::new(CanvasBackgroundEffect(
                        id,
                        &base_state,
                        base_state.clip.clone(),
                        group_effect.clone(),
                        layer.blend_mode,
                        false,
                    ))
                }
            });
            let properties = if let Some(effect) = &layer_effect {
                let mut state = base_state;
                state.effect = effect.clone();
                paint_artifact::ScopedPaintChunkProperties::state(self.context, state)
            } else {
                paint_artifact::ScopedPaintChunkProperties::state(self.context, base_state)
            };
            let item_type = if fixed {
                DisplayItemIdType::kFixedAttachmentBackground
            } else {
                DisplayItemIdType::kDocumentBackground
            };
            let drawing = DrawingRecorder::with_client(
                self.context,
                self.node,
                CanvasBackgroundDisplayItemId(self.node, item_type, layer_index + 1),
                crate::paint_chunker::DisplayItemClientInfo::from_fragment(fragment),
                rect,
            );
            let normalized_layer = layer_effect.as_ref().and_then(|_| {
                (layer.blend_mode != PaintBlendMode::kNormal).then(|| {
                    let mut layer = layer.clone();
                    layer.blend_mode = PaintBlendMode::kNormal;
                    layer
                })
            });
            self.PaintBackgroundImageSourceWithGeometry(
                normalized_layer.as_ref().unwrap_or(layer),
                paint_info,
                true,
                false,
                style,
                canvas.effective_zoom,
                Some((positioning, rect)),
                true,
            );
            drop(drawing);
            drop(properties);
        }
    }

    /// The second BoxFragmentPainter::PaintObject pass for a background whose
    /// canonical LayoutBox::BackgroundPaintLocation includes scrolling
    /// contents.  It is a distinct record in ContentsProperties; borders,
    /// shadows and theme decoration remain in border-box space.
    fn PaintContentsBackground(&self, paint_info: &PaintInfo<'c, 'o>) {
        let phase = paint_info.phase;
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        if fragment.paint.BackgroundTransfersToView() {
            return;
        }
        let style = FragmentStyle(fragment);
        let background_images = style_values::Backgrounds(style);
        let (background_color, paints_background_images) =
            BackgroundForPaintingForStyle(fragment, style, fragment.AutoDarkModePaused());
        let background_images = if paints_background_images {
            background_images.as_slice()
        } else {
            &[]
        };
        let Some(scroll) = fragment.ViewScrollContainer() else {
            return;
        };
        let Some(client) =
            crate::paint_chunker::DisplayItemClientInfo::from_scrolling_background(fragment)
        else {
            return;
        };
        let border_rect = ContentsBackgroundBorderRect(self.node, self.fragment_data, self.painters);
        let visual_rect = ScrollingBackgroundVisualRect(self.node, self.fragment_data);
        if border_rect.width <= 0.0
            || border_rect.height <= 0.0
            || !self.IsVisible(&visual_rect)
        {
            return;
        }
        self.context.borrow_mut().RegisterAuxiliaryClient(
            scroll.scrolling_background_client_id,
            fragment.paint.DisplayItemClientOwnerNodeId(),
            || {
                std::sync::Arc::from(format!(
                    "{} scrolling background",
                    fragment.paint.DisplayItemClientDebugName()
                ))
            },
        );
        let skip_under_invalidation_cache = self
            .context
            .borrow()
            .PaintUnderInvalidationCheckingEnabled()
            && ShouldSkipPaintUnderInvalidationChecking(fragment);
        let cache_skipper =
            skip_under_invalidation_cache.then(|| DisplayItemCacheSkipper::new(self.context));
        let background_id = DisplayItemId {
            client_id: scroll.scrolling_background_client_id,
            r#type: DisplayItemIdType::PaintPhaseToClipType(PaintPhase::kSelfBlockBackgroundOnly),
            fragment: self.node.DisplayItemFragment(),
        };
        // Source: box_fragment_painter.cc PaintBoxDecorationBackgroundWithRect
        // and view_painter.cc:265-279: the scrolling-background client's
        // DrawingDisplayItem is reused while that client is valid. Hit-test
        // and region-capture data below are recorded either way.
        let cached = cache_skipper.is_none()
            && self
                .context
                .borrow_mut()
                .UseCachedDrawingWithClient(background_id, client, None);
        if !cached {
        let _drawing = DrawingRecorder::with_client(
            self.context,
            self.node,
            background_id,
            client,
            visual_rect,
        );
        let isolates_layers = background_images
            .iter()
            .any(|layer| layer.blend_mode != PaintBlendMode::kNormal);
        let special_color_image_layer = IsSpecialBackgroundClip(style_values::BottomBackgroundClip(style))
            && background_color.alpha > 0.0
            && background_images.iter().any(|layer| {
                layer.paints_background_color && self.CanPaintBackgroundImage(layer, paint_info)
            });
        if isolates_layers {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayerBlend,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    blend_mode: PaintBlendMode::kNormal,
                    ..Default::default()
                },
                self.node,
            );
        }
        if background_color.alpha > 0.0 && !special_color_image_layer {
            let rect = BackgroundBoxRectWithin(self.node, style_values::BottomBackgroundClip(style), border_rect);
            if IsSpecialBackgroundClip(style_values::BottomBackgroundClip(style)) {
                self.BeginSpecialBackgroundClip(phase, PaintBlendMode::kNormal, border_rect);
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color: background_color,
                    ..Default::default()
                },
                self.node,
            );
            if IsSpecialBackgroundClip(style_values::BottomBackgroundClip(style)) {
                self.EndSpecialBackgroundClip(phase, style_values::BottomBackgroundClip(style));
            }
        }
        for layer in background_images.iter().rev() {
            if layer.shader.is_none() && layer.resource_id == 0 {
                continue;
            }
            let positioning = BackgroundBoxRectWithin(self.node, layer.origin, border_rect);
            let clip = BackgroundBoxRectWithin(self.node, layer.clip, border_rect);
            if IsSpecialBackgroundClip(layer.clip) {
                self.BeginSpecialBackgroundClip(phase, layer.blend_mode, border_rect);
                if special_color_image_layer && layer.paints_background_color {
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kDrawRect,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            rect: border_rect,
                            color: background_color,
                            ..Default::default()
                        },
                        self.node,
                    );
                }
                let mut source = layer.clone();
                source.clip = BackgroundBox::kBorderBox;
                source.blend_mode = PaintBlendMode::kNormal;
                self.PaintBackgroundImageSourceWithGeometry(
                    &source,
                    paint_info,
                    false,
                    false,
                    style,
                    fragment.paint.EffectiveZoom(),
                    Some((positioning, border_rect)),
                    true,
                );
                self.EndSpecialBackgroundClip(phase, layer.clip);
            } else {
                self.PaintBackgroundImageSourceWithGeometry(
                    layer,
                    paint_info,
                    false,
                    false,
                    style,
                    fragment.paint.EffectiveZoom(),
                    Some((positioning, clip)),
                    true,
                );
            }
        }
        if isolates_layers {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
        drop(_drawing);
        }
        drop(cache_skipper);
        let snapped_border_rect = self.PixelSnappedRect(&border_rect);
        if !paint_info.ShouldSkipBackground()
            && (fragment.paint.RegionCaptureCropId().is_some()
                || !fragment.paint.TrackedElementSubRects().is_empty())
        {
            self.RecordRegionCaptureAndTrackedElementDataForClient(
                snapped_border_rect,
                scroll.scrolling_background_client_id,
                client,
            );
        }
        self.RecordHitTestDataForClient(
            paint_info,
            snapped_border_rect,
            scroll.scrolling_background_client_id,
            client,
        );
    }

    /// The contents-space PaintObject pass of a scroll container whose
    /// background paints only in border-box space (box_fragment_painter.cc:
    /// 733-750 calls PaintObject with SetSkipsBackground(true) and
    /// SetIsPaintingBackgroundInContentsSpace(true) whenever
    /// LayoutBox::ScrollsOverflow()). PaintBoxDecorationBackground then skips
    /// the drawing and the region-capture data (:1418-1429) but still records
    /// the scrolling contents' hit-test data over the whole
    /// ScrollableOverflowRect expanded by the borders, with the scrolling
    /// background client (:1392-1410, :1440-1444). That record starts the
    /// scrolling contents' first chunk, so the chunk's bounds cover the
    /// scrolling contents and PendingLayer::CanMerge sees the text painted
    /// after it as not known to be on an opaque background unless the layer's
    /// opaque rect covers the whole scroller (pending_layer.cc:313-335).
    /// The caller has entered ScopedBoxContentsPaintState.
    fn RecordScrollingContentsHitTestData(&self, paint_info: &PaintInfo<'c, 'o>) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let Some(scroll) = fragment.ViewScrollContainer() else {
            return;
        };
        let Some(client) =
            crate::paint_chunker::DisplayItemClientInfo::from_scrolling_background(fragment)
        else {
            return;
        };
        let border_rect = ContentsBackgroundBorderRect(self.node, self.fragment_data, self.painters);
        let snapped_border_rect = self.PixelSnappedRect(&border_rect);
        // PaintController::RecordHitTestData (paint_controller.cc) ignores an
        // empty rect.
        if snapped_border_rect.width <= 0.0 || snapped_border_rect.height <= 0.0 {
            return;
        }
        self.context.borrow_mut().RegisterAuxiliaryClient(
            scroll.scrolling_background_client_id,
            fragment.paint.DisplayItemClientOwnerNodeId(),
            || {
                std::sync::Arc::from(format!(
                    "{} scrolling background",
                    fragment.paint.DisplayItemClientDebugName()
                ))
            },
        );
        self.RecordHitTestDataForClient(
            paint_info,
            snapped_border_rect,
            scroll.scrolling_background_client_id,
            client,
        );
    }

    fn PaintCanvasBackgroundInOnePropertyState(
        &self,
        paint_info: &PaintInfo<'c, 'o>,
        canvas: &CanvasBackgroundPaintView<'_>,
        view_background_rect: &std::cell::OnceCell<Option<PaintRect>>,
        fixed: bool,
        mut background_state: PropertyTreeState,
        paints_separate_backdrop: bool,
        paints_separate_effect: bool,
    ) {
        let style: &ComputedStyle = canvas.style;
        let effective_zoom = canvas.effective_zoom;
        let phase = paint_info.phase;
        let fragment = self
            .node
            .Fragment()
            .expect("root paint tree node has a fragment");
        let background_images = style_values::Backgrounds(style);
        let (background_color, paints_background_images) =
            BackgroundForPaintingForStyle(fragment, style, fragment.AutoDarkModePaused());
        let background_images = if paints_background_images {
            background_images.as_slice()
        } else {
            &[]
        };
        if fixed {
            background_state.transform = FragmentLocalBorderBoxTransform(self.node, self.fragment_data);
        }
        let view_rect = if fixed {
            ViewBackgroundRect(self.node, self.fragment_data, false)
        } else {
            *view_background_rect.get_or_init(|| ViewBackgroundRect(self.node, self.fragment_data, true))
        };
        let rect = ViewBackgroundRectInState(self.node, self.fragment_data, view_rect, &background_state)
            .expect("root canvas background must have a paint rectangle");
        if rect.width <= 0.0 || rect.height <= 0.0 || !self.IsVisible(&rect) {
            return;
        }
        if CanvasBackgroundMarksFirstPaint(fragment, self.DocumentResources(), background_color) {
            self.context.borrow_mut().SetFirstPainted();
        }
        let _properties = paint_artifact::ScopedPaintChunkProperties::state(
            self.context,
            background_state.clone(),
        );
        let canvas_color = if paints_separate_backdrop {
            background_color
        } else {
            CompositeColor(
                BaseBackgroundColor(fragment, self.DocumentResources()).unwrap_or_default(),
                background_color,
            )
        };
        let item_type = if fixed {
            DisplayItemIdType::kFixedAttachmentBackground
        } else {
            DisplayItemIdType::kDocumentBackground
        };
        // Source: view_painter.cc:135-147. The contents-space document
        // background belongs to the scrolling background client; the fixed
        // (border-box space) one to the LayoutView.
        let (client_id, client) = if fixed {
            (
                fragment.paint.DisplayItemClientId(),
                crate::paint_chunker::DisplayItemClientInfo::from_fragment(fragment),
            )
        } else {
            self.ViewContentsBackgroundClient()
        };
        let id = CanvasBackgroundDisplayItemIdForClient(self.node, client_id, item_type, 0);
        // Source: view_painter.cc:265-279 (PaintRootElementGroup). A valid
        // background client reuses its previous document background record.
        if self
            .context
            .borrow_mut()
            .UseCachedDrawingWithClient(id, client, None)
        {
            return;
        }
        let _drawing = DrawingRecorder::with_client(self.context, self.node, id, client, rect);
        let isolates_layers = background_images
            .iter()
            .any(|layer| layer.blend_mode != PaintBlendMode::kNormal);
        if isolates_layers && !paints_separate_effect {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayerBlend,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    blend_mode: PaintBlendMode::kNormal,
                    ..Default::default()
                },
                self.node,
            );
        }
        if canvas_color.alpha > 0.0 {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color: canvas_color,
                    source_overwrite: !paints_separate_backdrop
                        && ShouldClearCanvas(fragment, self.DocumentResources()),
                    ..Default::default()
                },
                self.node,
            );
        }
        for layer in background_images.iter().rev() {
            if layer.shader.is_none() && layer.resource_id == 0 {
                continue;
            }
            let positioning = if fixed {
                FixedBackgroundPositioningArea(self.node).unwrap_or_else(|| {
                    CanvasBackgroundPositioningBoxRectInStateFor(
                        self.node,
                        self.fragment_data,
                        canvas,
                        layer.origin,
                        &background_state,
                        rect,
                    )
                })
            } else {
                CanvasBackgroundPositioningBoxRectInStateFor(
                    self.node,
                    self.fragment_data,
                    canvas,
                    layer.origin,
                    &background_state,
                    rect,
                )
            };
            self.PaintBackgroundImageSourceWithGeometry(
                layer,
                paint_info,
                true,
                false,
                style,
                effective_zoom,
                Some((positioning, rect)),
                true,
            );
        }
        if isolates_layers && !paints_separate_effect {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
        drop(_drawing);
    }

    // box_painter_base.cc:1563-1605.  A text-clipped background is an
    // isolated source layer followed by a second layer whose alpha is applied
    // with DstIn.  Keeping this in the background DrawingRecorder is
    // important: the mask is part of the background display item, not a later
    // foreground effect that could also erase previously painted siblings.
    fn BeginSpecialBackgroundClip(
        &self,
        phase: PaintPhase,
        blend_mode: PaintBlendMode,
        mask_rect: PaintRect,
    ) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kSave,
                phase,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            self.node,
        );
        let radii = BackgroundRadii(self.node, BackgroundBox::kBorderBox, self.painters);
        if radii.HasRadius() {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kClipRoundedRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: mask_rect,
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(&radii),
                    corner_radii: radii,
                    antialias: true,
                    ..Default::default()
                },
                self.node,
            );
        }
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kClipRect,
                phase,
                node_id: fragment.ViewNodeId(),
                rect: mask_rect,
                ..Default::default()
            },
            self.node,
        );
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kSaveLayerBlend,
                phase,
                node_id: fragment.ViewNodeId(),
                blend_mode,
                ..Default::default()
            },
            self.node,
        );
    }

    fn EndSpecialBackgroundClip(&self, phase: PaintPhase, clip: BackgroundBox) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kSaveLayerDstIn,
                phase,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            self.node,
        );
        if matches!(
            clip,
            BackgroundBox::kBorderArea | BackgroundBox::kBorderAreaText
        ) {
            // BoxBorderPainter::PaintBorderArea ignores border color and
            // transparency while preserving the used
            // dotted/dashed/double/rounded border geometry.
            BoxBorderPainter::new(self.node, self.context, DecorationRect(self.node, self.fragment_data, self.painters))
                .PaintBorderArea(PaintPhase::kTextClip);
        }
        if matches!(clip, BackgroundBox::kText | BackgroundBox::kBorderAreaText) {
            self.PaintTextClipMask();
        }
        for _ in 0..3 {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    fn PaintSpecialClippedColor(&self, color: Color, clip: BackgroundBox, phase: PaintPhase) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let rect = self.PixelSnappedRect(&DecorationRect(self.node, self.fragment_data, self.painters));
        if !self.IsVisible(&rect) {
            return;
        }
        self.BeginSpecialBackgroundClip(phase, PaintBlendMode::kNormal, rect);
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawRect,
                phase,
                node_id: fragment.ViewNodeId(),
                rect,
                color,
                ..Default::default()
            },
            self.node,
        );
        self.EndSpecialBackgroundClip(phase, clip);
    }

    fn CanPaintBackgroundImage(
        &self,
        layer: &BackgroundImageLayer,
        paint_info: &PaintInfo<'c, 'o>,
    ) -> bool {
        if !layer.can_render {
            return false;
        }
        if layer.shader.is_some() {
            return true;
        }
        let Some(image) = FindAvailableImage(self.node, layer.resource_id) else {
            return false;
        };
        !paint_info.IsPrivacyPreserving() || image.is_cors_same_origin
    }

    fn PaintSpecialClippedBackgroundImage(
        &self,
        layer: &BackgroundImageLayer,
        paint_info: &PaintInfo<'c, 'o>,
        background_color: Option<Color>,
    ) {
        let phase = paint_info.phase;
        let rect = self.PixelSnappedRect(&DecorationRect(self.node, self.fragment_data, self.painters));
        if !self.IsVisible(&rect) {
            return;
        }
        self.BeginSpecialBackgroundClip(phase, layer.blend_mode, rect);
        if let Some(color) = background_color {
            let fragment = self
                .node
                .Fragment()
                .expect("paint tree node has a fragment");
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color,
                    ..Default::default()
                },
                self.node,
            );
        }
        let mut source = layer.clone();
        source.clip = BackgroundBox::kBorderBox;
        source.blend_mode = PaintBlendMode::kNormal;
        // The isolated source still uses the ordinary background geometry,
        // including local attachment, stitched decorations and rounded border
        // clipping.  Only the final effective clip is replaced by the text or
        // border-area mask below.
        self.PaintBackgroundImageSource(&source, paint_info, true, false);
        self.EndSpecialBackgroundClip(phase, layer.clip);
    }

    // box_fragment_painter.cc:2135-2175.  The special phase walks the
    // fragment descendants directly, including self-painting layers, because
    // the layer-tree walk has no independent kTextClip pass.  The mask text
    // is drawn into the background's own DrawingRecorder
    // (box_painter_base.cc PaintFillLayerTextFillBox: BeginLayer(kDstIn),
    // PaintTextClipMask, EndLayer); like Chromium's kTextClip PaintObject it
    // opens no descendant property scopes of its own.
    fn PaintTextClipMask(&self) {
        for child in self.node.Children() {
            self.PaintTextClipSubtree(child);
        }
    }

    fn PaintTextClipSubtree(&self, node: PaintObject<'_, '_>) {
        let Some(fragment) = node.Fragment() else {
            return;
        };
        if fragment.ViewHidden() {
            return;
        }
        // Chromium's kTextClip block-child traversal excludes floating
        // descendants, including self-painting floating layers
        // (box_fragment_painter.cc:1160-1180).
        if fragment.paint.Floating() != FloatSide::kNone {
            return;
        }
        if fragment.paint.HasSource()
            && StyleIsVisible(FragmentStyle(fragment))
            && matches!(
                fragment.ViewKind(),
                FragmentKind::kText | FragmentKind::kGeneratedText
            )
        {
            let input = PaintInfo::new(self.context, PaintPhase::kTextClip);
            let paint_state = crate::scoped_paint_state::ScopedPaintState::new(node, &input);
            BoxFragmentPainter::new(node, self.context).PaintText(paint_state.GetPaintInfo());
        }
        for child in node.Children() {
            self.PaintTextClipSubtree(child);
        }
    }

    fn PaintBackgroundImage(
        &self,
        layer: &BackgroundImageLayer,
        paint_info: &PaintInfo<'c, 'o>,
        already_clipped: bool,
        background_color: Option<Color>,
    ) {
        if !self.CanPaintBackgroundImage(layer, paint_info) {
            return;
        }
        if IsSpecialBackgroundClip(layer.clip) {
            self.PaintSpecialClippedBackgroundImage(layer, paint_info, background_color);
            return;
        }
        self.PaintBackgroundImageSource(layer, paint_info, already_clipped, true);
    }

    fn PaintBackgroundImageSource(
        &self,
        layer: &BackgroundImageLayer,
        paint_info: &PaintInfo<'c, 'o>,
        already_clipped: bool,
        apply_border_bleed_avoidance: bool,
    ) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        self.PaintBackgroundImageSourceWithGeometry(
            layer,
            paint_info,
            already_clipped,
            apply_border_bleed_avoidance,
            FragmentStyle(fragment),
            fragment.paint.EffectiveZoom(),
            None,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn PaintBackgroundImageSourceWithGeometry(
        &self,
        layer: &BackgroundImageLayer,
        paint_info: &PaintInfo<'c, 'o>,
        already_clipped: bool,
        apply_border_bleed_avoidance: bool,
        paint_style: &ComputedStyle,
        effective_zoom: f32,
        geometry_override: Option<(PaintRect, PaintRect)>,
        ignore_border_radius: bool,
    ) {
        if !self.CanPaintBackgroundImage(layer, paint_info) {
            return;
        }
        let phase = paint_info.phase;
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let attachment = EffectiveBackgroundAttachment(self.node, layer);
        let has_geometry_override = geometry_override.is_some();
        let (positioning, mut clip, local_outer_clip) = if let Some((positioning, clip)) =
            geometry_override
        {
            (positioning, clip, None)
        } else {
            match attachment {
                BackgroundAttachment::kScroll => (
                    BackgroundPositioningBoxRect(self.node, self.fragment_data, self.painters, layer.origin),
                    BackgroundBoxRect(self.node, self.fragment_data, self.painters, layer.clip),
                    None,
                ),
                BackgroundAttachment::kFixed => {
                    let positioning = FixedBackgroundPositioningArea(self.node)
                        .unwrap_or_else(|| BackgroundPositioningBoxRect(self.node, self.fragment_data, self.painters, layer.origin));
                    (positioning, BackgroundBoxRect(self.node, self.fragment_data, self.painters, layer.clip), None)
                }
                BackgroundAttachment::kLocal => {
                    let scrolled_border = LocalBackgroundBorderRect(self.node, self.fragment_data, self.painters);
                    (
                        BackgroundBoxRectWithin(self.node, layer.origin, scrolled_border),
                        BackgroundBoxRectWithin(self.node, layer.clip, scrolled_border),
                        // The box's InnerBorderRadiusClip, else its
                        // OverflowClip (fragment_data.cc:111-121 ContentsClip
                        // order), in the local space this painter records in.
                        match self.fragment_data {
                            Some(data) => data
                                .PaintProperties()
                                .and_then(|properties| {
                                    properties
                                        .InnerBorderRadiusClip()
                                        .or_else(|| properties.OverflowClip())
                                })
                                .and_then(|clip| {
                                    paint_artifact::property_cell::with_access(|access| {
                                        let state = clip.state(access);
                                        state.rect.map(|rect| (rect, state.radii))
                                    })
                                }),
                            None => self
                                .node
                                .local_inner_border_radius_clip()
                                .map(|rect| (rect, self.node.local_inner_border_radius_radii()))
                                .or_else(|| {
                                    self.node
                                        .local_clip()
                                        .map(|rect| (rect, self.node.local_clip_radii()))
                                }),
                        },
                    )
                }
            }
        };
        // BackgroundImageGeometry keeps the image destination independent from
        // the later rounded-border bleed clip.  In particular, an opaque border
        // contracts the destination from this original paint rectangle rather
        // than from the already half-border-inset bleed rectangle.
        let destination_paint_rect = clip;
        let mut image_paint_rect = clip;
        let mut radii = if ignore_border_radius {
            PaintCornerRadii::default()
        } else {
            BackgroundRadiiForRect(self.node, layer.clip, clip)
        };
        if apply_border_bleed_avoidance
            && attachment != BackgroundAttachment::kLocal
            && layer.clip == BackgroundBox::kBorderBox
        {
            if let Some(bleed_inset) = BackgroundBleedInset(self.node, self.painters) {
                clip.x += bleed_inset.left;
                clip.y += bleed_inset.top;
                clip.width = (clip.width - bleed_inset.left - bleed_inset.right).max(0.0);
                clip.height = (clip.height - bleed_inset.top - bleed_inset.bottom).max(0.0);
                let border_box = BackgroundBoxRect(self.node, self.fragment_data, self.painters, BackgroundBox::kBorderBox);
                radii = ResolveCornerRadiiForStyle(
                    paint_style,
                    &fragment.BorderSides(),
                    Size {
                        width: border_box.width,
                        height: border_box.height,
                    },
                    bleed_inset,
                );
                let border = IncludedBorderEdges(fragment);
                image_paint_rect.x += border.left;
                image_paint_rect.y += border.top;
                image_paint_rect.width =
                    (image_paint_rect.width - border.left - border.right).max(0.0);
                image_paint_rect.height =
                    (image_paint_rect.height - border.top - border.bottom).max(0.0);
            }
        }
        if positioning.width <= 0.0
            || positioning.height <= 0.0
            || clip.width <= 0.0
            || clip.height <= 0.0
            || !self.IsVisible(&clip)
        {
            return;
        }
        if !layer.position.x.is_finite() || !layer.position.y.is_finite() {
            panic!("background position must be finite");
        }
        let image = if layer.shader.is_some() {
            None
        } else {
            Some(FindImage(self.node, layer.resource_id))
        };
        let image_orientation = image.map_or(image_resource::ImageOrientation::kDefault, |image| {
            if paint_style.ImageOrientation()
                == foundation::RespectImageOrientationEnum::kRespectImageOrientation
            {
                image.orientation
            } else {
                image_resource::ImageOrientation::kDefault
            }
        });
        let tile_size = ResolveBackgroundTileSize(
            layer,
            &positioning,
            image,
            image_orientation,
            f64::from(effective_zoom),
        );
        if tile_size.width == 0.0 || tile_size.height == 0.0 {
            return;
        }
        let resolved = ResolveBackgroundTile(layer, &positioning, tile_size);
        let tile = resolved.tile_rect;
        let repeat_x = resolved.repeat_x;
        let repeat_y = resolved.repeat_y;
        let destination = ResolveBackgroundDestinationRects(
            self.node, self.fragment_data,
            layer,
            phase,
            attachment,
            destination_paint_rect,
            has_geometry_override,
        );
        let snapped_tile = self.PixelSnappedRect(&tile);
        let unsnapped_image_destination =
            ConstrainBackgroundDestinationToTile(destination.unsnapped, tile, repeat_x, repeat_y);
        let image_destination = ConstrainBackgroundDestinationToTile(
            destination.snapped,
            snapped_tile,
            repeat_x,
            repeat_y,
        );
        if image_destination.width <= 0.0 || image_destination.height <= 0.0 {
            return;
        }
        let bitmap_tile_scale = if let Some(image) = image {
            let (width, height) =
                image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
            Offset {
                x: tile.width / width,
                y: tile.height / height,
            }
        } else {
            resolved.tile_scale
        };
        let document_image_container_key = image.and_then(|image| {
            ResolveDocumentImageContainerKey(
                image,
                Size {
                    width: tile.width,
                    height: tile.height,
                },
                f64::from(effective_zoom),
                self.DocumentResources(),
                (!paint_style.ColorSchemeFlagsIsNormal())
                    .then_some(u8::from(matches!(
                        paint_style.UsedColorScheme(),
                        layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
                    ))),
            )
        });
        if browser_tracing::enabled() {
            if let (Some(image), Some(container)) = (image, &document_image_container_key) {
                browser_tracing::instant(
                    "paint_record",
                    "PaintRecord.DocumentBackgroundContainer",
                    &[
                        ("tile_width", tile.width),
                        ("tile_height", tile.height),
                        ("image_width", f64::from(image.width)),
                        ("image_height", f64::from(image.height)),
                        ("container_width", f64::from(container.width)),
                        ("container_height", f64::from(container.height)),
                        ("size_mode", layer.size_mode as i32 as f64),
                    ],
                );
            }
        }
        let no_repeat_bitmap_destination = if image.is_some() && !repeat_x && !repeat_y {
            let image_origin = self.PixelSnappedOffset(Offset {
                x: tile.x,
                y: tile.y,
            });
            let full_destination = PaintRect {
                x: image_origin.x,
                y: image_origin.y,
                width: tile.width.round(),
                height: tile.height.round(),
            };
            let clipped_destination = IntersectPaintRects(image_destination, full_destination);
            if clipped_destination.width <= 0.0 || clipped_destination.height <= 0.0 {
                return;
            }
            // cpp: background_image_geometry.cc:101-176 SetNoRepeatX/Y: only a
            // positive offset moves the dest rect and rounds its origin (zero
            // phase); a non-positive offset leaves the dest at the snapped
            // positioning area and keeps the unsnapped offset as the phase.
            // box_painter_base.cc:719-772 OptimizeToSingleTileDraw then maps
            // the snapped dest into the tile placed at snapped_dest.offset +
            // ComputePhase(), so the visible source subset starts at a
            // fractional source offset and the image keeps its sub-pixel
            // position ("The phase is never snapped", :799), as the tiled
            // path's TiledBitmapPhaseTile does.
            let phase_tile = TiledBitmapPhaseTile(
                tile,
                snapped_tile,
                destination.unsnapped,
                destination.snapped,
                false,
                false,
            );
            let full_destination = PaintRect {
                x: phase_tile.x,
                y: phase_tile.y,
                ..full_destination
            };
            Some((full_destination, clipped_destination))
        } else {
            None
        };
        let gradient_destination = layer.shader.as_ref().map(|_| {
            IntersectPaintRects(
                image_destination,
                self.PixelSnappedRect(&image_paint_rect),
            )
        });
        if gradient_destination
            .is_some_and(|destination| destination.width <= 0.0 || destination.height <= 0.0)
        {
            return;
        }
        let opens_attachment_clip = !already_clipped || local_outer_clip.is_some();
        if opens_attachment_clip {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
        if let Some((outer_clip, outer_radii)) = local_outer_clip {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: if outer_radii.HasRadius() {
                        DisplayItemType::kClipRoundedRect
                    } else {
                        DisplayItemType::kClipRect
                    },
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: outer_clip,
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &outer_radii,
                    ),
                    corner_radii: outer_radii,
                    antialias: outer_radii.HasRadius(),
                    ..Default::default()
                },
                self.node,
            );
        }
        if !already_clipped || local_outer_clip.is_some() {
            let paint_clip = if radii.HasRadius() {
                self.PixelSnappedRect(&clip)
            } else {
                clip
            };
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: if radii.HasRadius() {
                        DisplayItemType::kClipRoundedRect
                    } else {
                        DisplayItemType::kClipRect
                    },
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: paint_clip,
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(&radii),
                    corner_radii: radii,
                    antialias: radii.HasRadius(),
                    ..Default::default()
                },
                self.node,
            );
        }
        if let Some(shader) = layer.shader.as_ref() {
            let gradient_tile = snapped_tile;
            let gradient_destination = gradient_destination
                .expect("gradient destination must be resolved before recording");
            let mut item = DisplayItem {
                r#type: if repeat_x || repeat_y {
                    DisplayItemType::kDrawTiledGradient
                } else {
                    DisplayItemType::kDrawGradientRect
                },
                phase,
                node_id: fragment.ViewNodeId(),
                rect: gradient_destination,
                tile_rect: gradient_tile,
                repeat_x,
                repeat_y,
                background_repeat_x: resolved.rule_x,
                background_repeat_y: resolved.rule_y,
                blend_mode: layer.blend_mode,
                tile_scale: resolved.tile_scale,
                tile_spacing: resolved.tile_spacing,
                ..Default::default()
            };
            item.paint_shader = Some(ResolvePaintShader(
                shader,
                self.DocumentResources(),
                Offset {
                    x: gradient_tile.x,
                    y: gradient_tile.y,
                },
                Some(Size {
                    width: gradient_tile.width,
                    height: gradient_tile.height,
                }),
            ));
            self.context.borrow_mut().Append(item, self.node);
        } else if repeat_x || repeat_y {
            let image = image.expect("bitmap background requires image");
            let (source_width, source_height) =
                image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
            let source_rect = PaintRect {
                x: 0.0,
                y: 0.0,
                width: source_width,
                height: source_height,
            };
            let use_dark_mode_for_image = GetImageAutoDarkModeForStyle(
                paint_style,
                self.DocumentResources()
                    .map_or(1.0, |resources| resources.layout_zoom_factor),
                clip,
                source_rect,
                ElementRole::kBackground,
            )
            .ShouldUseRasterDarkMode();
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawTiledImage,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: image_destination,
                    source_rect,
                    // The box origin is snapped (the phase is relative to
                    // SnappedDestRect) but the tile offset inside the box is
                    // not; see TiledBitmapPhaseTile.
                    tile_rect: TiledBitmapPhaseTile(
                        tile,
                        snapped_tile,
                        destination.unsnapped,
                        destination.snapped,
                        repeat_x,
                        repeat_y,
                    ),
                    resource_id: image.id,
                    image_interpolation_quality: paint_style.GetInterpolationQuality(),
                    dynamic_range_limit: *paint_style.GetDynamicRangeLimit(),
                    image_orientation,
                    use_dark_mode_for_image,
                    document_image_container_key: document_image_container_key.clone(),
                    repeat_x,
                    repeat_y,
                    background_repeat_x: resolved.rule_x,
                    background_repeat_y: resolved.rule_y,
                    blend_mode: layer.blend_mode,
                    tile_scale: bitmap_tile_scale,
                    tile_spacing: resolved.tile_spacing,
                    ..Default::default()
                },
                self.node,
            );
        } else {
            let image = image.expect("bitmap background requires image");
            let (source_width, source_height) =
                image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
            let (full_destination, image_destination) = no_repeat_bitmap_destination
                .expect("no-repeat bitmap destination must be resolved before recording");
            let full_source_rect = PaintRect {
                x: 0.0,
                y: 0.0,
                width: source_width,
                height: source_height,
            };
            let source_rect = CropBackgroundSourceRect(
                full_source_rect,
                full_destination,
                image_destination,
                unsnapped_image_destination,
                Size {
                    width: tile.width,
                    height: tile.height,
                },
            );
            let use_dark_mode_for_image = GetImageAutoDarkModeForStyle(
                paint_style,
                self.DocumentResources()
                    .map_or(1.0, |resources| resources.layout_zoom_factor),
                image_destination,
                source_rect,
                ElementRole::kBackground,
            )
            .ShouldUseRasterDarkMode();
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawImageRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    // BackgroundImageGeometry snaps the no-repeat origin before
                    // snapping the destination size; the phase retains its size.
                    rect: image_destination,
                    source_rect,
                    resource_id: image.id,
                    image_interpolation_quality: paint_style.GetInterpolationQuality(),
                    dynamic_range_limit: *paint_style.GetDynamicRangeLimit(),
                    image_orientation,
                    use_dark_mode_for_image,
                    document_image_container_key,
                    background_repeat_x: resolved.rule_x,
                    background_repeat_y: resolved.rule_y,
                    blend_mode: layer.blend_mode,
                    tile_scale: bitmap_tile_scale,
                    tile_spacing: resolved.tile_spacing,
                    ..Default::default()
                },
                self.node,
            );
        }
        if opens_attachment_clip {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    // cpp: paint/box_painter_base.cc:1745-1775
    // Chromium coordination: box_fragment_painter.cc:1721-1737.
    pub fn PaintBorder(&self, phase: PaintPhase, bleed_avoidance: BackgroundBleedAvoidance) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let paint = &fragment.paint;
        if fragment.ViewHasCollapsedBorders() {
            return;
        }
        if NinePieceImagePainter::Paint(self.node, self.context, phase) {
            return;
        }
        let sides = &fragment.BorderSides();
        let widths = [
            if sides.top { fragment.Borders().top } else { 0.0 },
            if sides.right { fragment.Borders().right } else { 0.0 },
            if sides.bottom {
                fragment.Borders().bottom
            } else {
                0.0
            },
            if sides.left { fragment.Borders().left } else { 0.0 },
        ];
        // BorderEdge::HasVisibleColorAndStyle over the style's
        // GetBorderEdgeInfo (box_border_painter.cc; computed_style.cc).
        let style = FragmentStyle(fragment);
        let mut has_paintable_border = false;
        for (edge, width) in widths.into_iter().enumerate() {
            has_paintable_border |= width > 0.0
                && paint.BorderStyles()[edge] != BorderLineStyle::kNone
                && crate::fragment_style::StyleBorderColor(style, edge).alpha > 0.0;
        }
        if !has_paintable_border {
            return;
        }
        BoxBorderPainter::new(self.node, self.context, DecorationRect(self.node, self.fragment_data, self.painters))
            .PaintBorder(phase, bleed_avoidance);
    }

    fn PaintText(&self, paint_info: &PaintInfo<'c, 'o>) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let phase = paint_info.phase;
        let privacy_preserving = paint_info.IsPrivacyPreserving();
        if !PaintsTextInPhase(phase) {
            return;
        }
        // The text fragment's live style (fragment.Style()).
        let style = FragmentStyle(fragment);
        // HighlightPainter's ::selection layer style
        // (HighlightStyleUtils::HighlightPaintingStyle), each value read from
        // the live styles only while painting selected content.
        let selection_style = &layout::result::SelectionPaintingStyle::new(style, fragment.paint.TextTheme());
        let text_clip = phase == PaintPhase::kTextClip;
        let svg = fragment.SvgTextPaint();
        if svg.as_ref().is_some_and(|svg| svg.hidden) {
            return;
        }
        // Read the resident item facts once per text paint; each read walks
        // the live FragmentItem (FragmentItem::IsEllipsis, TextFitScale, ...).
        let text_item_facts = fragment.ViewTextItemFacts();
        if PaintContext::TextSource(self.node).is_none()
            && text_item_facts.2.is_none()
        {
            return;
        }
        // TextFragmentPainter records this text item, including its shadows,
        // symbol marker and decorations; glyph runs are paint-record ops.
        // text_fragment_painter.cc:429-444: source SelfInkOverflowRect is
        // moved by the physical fragment offset, then enclosed to pixels.
        let in_drawing = self.context.borrow().InDrawingRecorder();
        let drawing_type = DisplayItemIdType::PaintPhaseToDrawingType(phase);
        // One read of the item's visual rect serves both the drawing bounds
        // and the cull test below.
        let item_visual_rect = FragmentVisualRect(self.node, self.fragment_data);
        let visual_rect = (!in_drawing).then(|| {
            let mut visual_rect = item_visual_rect;
            // SkGlyphRunPainter's analytic/LCD coverage may touch the source
            // pixel immediately outside the geometric glyph bounds. Blink's
            // cc raster backing does not clip that coverage at a tight content
            // layer edge. Our retained layers can be content-tight, so carry
            // the same one-device-pixel raster fringe into their bounds.
            let scale = self.DocumentResources()
                .map_or(1.0, |resources| resources.ArtifactToDeviceScale())
                .max(f64::MIN_POSITIVE);
            let fringe = 1.0 / scale;
            visual_rect.x -= fringe;
            visual_rect.y -= fringe;
            visual_rect.width += fringe * 2.0;
            visual_rect.height += fringe * 2.0;
            visual_rect
        });
        let control_selection_state = (!text_clip)
            .then(|| self.context.borrow().text_control_selection)
            .flatten()
            .filter(|state| fragment.paint.TextControlHost() == Some(state.host_id));
        let control_caret = (!text_clip)
            .then(|| self.context.borrow().caret)
            .flatten()
            .filter(|state| fragment.paint.TextControlHost() == state.text_control_host);
        let range_rect = |range: (u32, u32), selects_soft_line_break: bool| {
            PaintContext::TextSource(self.node)
                .and_then(|cursor| {
                    cursor.TextSelectionRangeRect(range.0, range.1, selects_soft_line_break)
                })
                .map(|local| {
                    let text_origin = TextPaintOriginFor(self.node, self.fragment_data);
                    // ComputePhysicalBoxGeometry preserves selection_offset
                    // before applying the physical line-top snap, so adjacent
                    // selection backgrounds remain flush across line boxes.
                    PaintRect {
                        x: text_origin.x + local.x,
                        y: self.PaintOffset().y + local.y,
                        width: local.width,
                        height: local.height,
                    }
                })
        };
        let control_selection = control_selection_state.and_then(|state| {
            let end = fragment.ViewTextEnd()?;
            let range = (state.start.max(fragment.ViewTextStart()?), state.end.min(end));
            if range.0 >= range.1 {
                return None;
            }
            range_rect(range, state.end > end).map(|rect| (range, rect))
        });
        // The document selection is usually absent: test it before reading
        // the item's control host and user-select from the live source.
        let document_selection = (!text_clip)
        .then(|| self.context.borrow().document_selection)
        .flatten()
        .and_then(|selection| {
            if selection.Collapsed() {
                return None;
            }
            if fragment.paint.TextControlHost().is_some()
                || (FragmentStyle(fragment).UsedUserSelect() == ::style_values::EUserSelect::kNone)
            {
                return None;
            }
            let (start, end) = selection.Ordered();
            let order = fragment.paint.LogicalTreeOrder();
            if order < start.tree_order || order > end.tree_order {
                return None;
            }
            let mut range_start = fragment.ViewTextStart()?;
            let mut range_end = fragment.ViewTextEnd()?;
            if order == start.tree_order {
                range_start = range_start.max(start.offset);
            }
            if order == end.tree_order {
                range_end = range_end.min(end.offset);
            }
            let selects_soft_line_break =
                order < end.tree_order || order == end.tree_order && end.offset > range_end;
            (range_start < range_end).then_some(((range_start, range_end), selects_soft_line_break))
        })
        .and_then(|(range, selects_soft_line_break)| {
            range_rect(range, selects_soft_line_break).map(|rect| (range, rect))
        });
        let selection = if !text_clip && text_item_facts.2.is_none() {
            control_selection.or(document_selection)
        } else {
            None
        };
        let selection_range = selection.map(|(range, _)| range);
        let selection_rect = selection.map(|(_, rect)| rect);
        // text_fragment_painter.cc:395-411,465-480. Selection painting needs a
        // non-empty range, but a zero-width fragment may still own one of the
        // document selection endpoints. Keep the bounds candidate independent
        // so its metadata survives cached drawing reuse as in Chromium.
        let selection_for_bounds = (phase == PaintPhase::kForeground
            && self.context.borrow().selection_handles_visible
            && !text_clip
            && text_item_facts.2.is_none()
            && !text_item_facts.0
            && !fragment.paint.IsPrinting())
            .then(|| {
                let fragment_start = fragment.ViewTextStart()?;
                let fragment_end = fragment.ViewTextEnd()?;
                let control = control_selection_state.and_then(|state| {
                    let range = (state.start, state.end);
                    let state = RefineSelectionStateForTextFragment(
                        SelectionState::kStartAndEnd,
                        fragment_start,
                        fragment_end,
                        Some(range.0),
                        Some(range.1),
                    );
                    if state == SelectionState::kNone {
                        return None;
                    }
                    let selected = (fragment_start.max(range.0), fragment_end.min(range.1));
                    let selects_soft_line_break = range.1 > fragment_end;
                    range_rect(selected, selects_soft_line_break).map(|rect| (state, rect))
                });
                let document = (fragment.paint.TextControlHost().is_none()
                    && !(FragmentStyle(fragment).UsedUserSelect() == ::style_values::EUserSelect::kNone))
                .then(|| self.context.borrow().document_selection)
                .flatten()
                .and_then(|selection| {
                    if selection.Collapsed() {
                        return None;
                    }
                    let (start, end) = selection.Ordered();
                    let order = fragment.paint.LogicalTreeOrder();
                    let state = if order == start.tree_order && order == end.tree_order {
                        SelectionState::kStartAndEnd
                    } else if order == start.tree_order {
                        SelectionState::kStart
                    } else if order == end.tree_order {
                        SelectionState::kEnd
                    } else if order > start.tree_order && order < end.tree_order {
                        SelectionState::kInside
                    } else {
                        SelectionState::kNone
                    };
                    let state = RefineSelectionStateForTextFragment(
                        state,
                        fragment_start,
                        fragment_end,
                        (order == start.tree_order).then_some(start.offset),
                        (order == end.tree_order).then_some(end.offset),
                    );
                    if state == SelectionState::kNone {
                        return None;
                    }
                    let selected = (
                        if order == start.tree_order {
                            fragment_start.max(start.offset)
                        } else {
                            fragment_start
                        },
                        if order == end.tree_order {
                            fragment_end.min(end.offset)
                        } else {
                            fragment_end
                        },
                    );
                    let selects_soft_line_break = order < end.tree_order
                        || order == end.tree_order && end.offset > selected.1;
                    range_rect(selected, selects_soft_line_break).map(|rect| (state, rect))
                });
                control.or(document)
            })
            .flatten();
        // Chromium: box_fragment_painter.cc:2016-2022. A selected <br> has no
        // ink overflow but still owns selection paint; every other text item
        // is culled by its source fragment visual rect.
        let local_ink_overflow = PaintRect {
            x: item_visual_rect.x - self.PaintOffset().x,
            y: item_visual_rect.y - self.PaintOffset().y,
            width: item_visual_rect.width,
            height: item_visual_rect.height,
        };
        if !paint_info.IntersectsCullRect(local_ink_overflow, self.PaintOffset())
            && !(fragment.ViewIsLineBreak() && selection.is_some())
        {
            return;
        }
        // text_fragment_painter.cc:694-696,801-804.
        let selection_background = selection_rect.filter(|_| {
            phase != PaintPhase::kSelectionDragImage && !text_clip && !fragment.paint.IsPrinting()
        });
        let append_selection_background = || {
            let Some(rect) = selection_background else {
                return;
            };
            // highlight_painter.cc:63-75,882-900,1006-1028: transparent or
            // empty highlights do not record a draw, and the physical
            // background is pixel-snapped before it reaches GraphicsContext.
            if selection_style.background_color().alpha <= 0.0
                || rect.width <= 0.0
                || rect.height <= 0.0
            {
                return;
            }
            let rect = self.PixelSnappedRect(&rect);
            if rect.width <= 0.0 || rect.height <= 0.0 {
                return;
            }
            let color = InvertColorIfNeededForFragment(
                fragment,
                selection_style.background_color(),
                ElementRole::kSelection,
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color,
                    ..Default::default()
                },
                self.node,
            );
        };
        // text_fragment_painter.cc:54-62,480-493: when selection painting is
        // present, its complete text drawing uses LayoutText's independent
        // selection DisplayItemClient for cache identity and invalidation.
        let selection_client = selection_rect.and_then(|_| {
            crate::paint_chunker::DisplayItemClientInfo::from_selection(fragment).map(|client| {
                (
                    DisplayItemId {
                        client_id: fragment.paint.SelectionClientId(),
                        r#type: drawing_type,
                        fragment: self.node.DisplayItemFragment(),
                    },
                    client,
                )
            })
        });
        let _selection_bounds_recorder = selection_for_bounds.map(|(state, rect)| {
            SelectionBoundsRecorder::new(
                state,
                self.PixelSnappedRect(&rect),
                self.context,
                fragment.paint.Direction(),
                fragment.paint.WritingMode(),
            )
        });
        let cached = visual_rect.is_some_and(|_| {
            if let Some((id, client)) = selection_client {
                let debug = self.context.borrow().DebugInfoEnabled().then(|| {
                    (
                        fragment.paint.DisplayItemClientOwnerNodeId(),
                        Arc::<str>::from(format!(
                            "{} selection",
                            fragment.paint.DisplayItemClientDebugName()
                        )),
                    )
                });
                self.context
                    .borrow_mut()
                    .UseCachedDrawingWithClient(id, client, debug)
            } else {
                DrawingRecorder::UseCachedDrawingIfPossible(self.context, self.node, drawing_type)
            }
        });
        if cached {
            return;
        }
        // TextFragmentPainter::Paint resolves the text paint style (TextPainter
        // / TextPaintStyle), SVG paints and the block caret only after its
        // DrawingRecorder cache check (text_fragment_painter.cc:480-493)
        // declined reuse; a cached item reads none of them.
        //
        // text_fragment_painter.cc:852-869. The native caret carries the
        // original DOM anchor/OffsetMapping boundary, independently of its
        // painter block or bidi-adjusted cursor. Layout matches ::first-letter
        // through the associated text owner and resolves the text style.
        let block_caret_text = if !fragment.paint.IsPrinting()
            && !paint_info.IsRenderingResourceSubtree()
            && phase != PaintPhase::kTextClip
            && foundation::RuntimeEnabledFeatures::CSSCaretColorWithOptionalSecondValueEnabled()
        {
            let context = self.context.borrow();
            context
                .caret
                .zip(PaintContext::TextSource(self.node))
                .and_then(|(caret, cursor)| {
                    let (offset, color) = caret.BlockCaretTextPaint(cursor)?;
                    let local = cursor.TextRangeRect(offset, offset + 1)?;
                    Some((local, color))
                })
        } else {
            None
        };
        let svg_fill_context = crate::svg_context_paints::ResolveFor(style, false, paint_info);
        let svg_stroke_context = crate::svg_context_paints::ResolveFor(style, true, paint_info);
        let svg_fill = svg_fill_context
            .as_ref()
            .map_or(style_values::SvgFill(style), |paint| paint.color);
        let svg_stroke = svg_stroke_context
            .as_ref()
            .map_or(style_values::SvgStroke(style), |paint| paint.color);
        // The text's own `url()` paint servers (SVGObjectPainter::PreparePaint
        // → LayoutSVGResourcePaintServer::ApplyShader), read through the
        // fragment's SVGResources and shared by `Arc`; a context paint
        // replaces them. Only SVG text paints with them.
        let svg_object_bounding_box = svg.as_ref().map(|svg| PaintRect {
            x: svg.visual_rect.offset.x,
            y: svg.visual_rect.offset.y,
            width: svg.visual_rect.size.width,
            height: svg.visual_rect.size.height,
        });
        let own_svg_server = |stroke: bool, context: bool| {
            if context {
                return None;
            }
            crate::svg_context_paints::SvgPaintServerFor(
                fragment,
                style,
                stroke,
                svg_object_bounding_box?,
            )
        };
        let svg_own_fill_server = own_svg_server(false, svg_fill_context.is_some());
        let svg_own_stroke_server = own_svg_server(true, svg_stroke_context.is_some());
        let svg_fill_server = svg_fill_context
            .as_ref()
            .map_or(svg_own_fill_server.as_deref(), |paint| {
                paint.server.as_ref()
            });
        let svg_stroke_server = svg_stroke_context
            .as_ref()
            .map_or(svg_own_stroke_server.as_deref(), |paint| {
                paint.server.as_ref()
            });
        let force_white_background = ShouldForceWhiteBackgroundForPrintEconomy(fragment);
        // TextPainter::TextPaintingStyle (text_painter.cc): fill and stroke
        // colors are the fragment style's VisitedDependentColor of
        // -webkit-text-fill-color / -webkit-text-stroke-color.
        let computed_style = FragmentStyle(fragment);
        let fill_color = StyleVisitedColor(computed_style, ColorLonghand::kWebkitTextFillColor);
        let stroke_color =
            StyleVisitedColor(computed_style, ColorLonghand::kWebkitTextStrokeColor);
        let text_fill_color = if force_white_background {
            TextColorForWhiteBackground(fill_color)
        } else {
            fill_color
        };
        let text_stroke_color = if force_white_background {
            TextColorForWhiteBackground(stroke_color)
        } else {
            stroke_color
        };
        let mask_color = Color {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
            alpha: 1.0,
        };
        let glyph_runs = self.context.borrow_mut().TextGlyphRuns(self.node);
        let drawing = visual_rect.map(|visual_rect| {
            if let Some((id, client)) = selection_client {
                DrawingRecorder::with_client(self.context, self.node, id, client, visual_rect)
            } else {
                DrawingRecorder::new(self.context, self.node, drawing_type, visual_rect)
            }
        });
        // Blink: core/paint/text_fragment_painter.cc:721-733. The selection
        // can extend past the ink to the line edges. Include it in the old
        // drawing's invalidation bounds when the range shrinks or disappears.
        if let (Some(recorder), Some(mut rect)) = (&drawing, selection_background) {
            if let Some(svg) = &svg {
                rect.x /= svg.scaling_factor;
                rect.y /= svg.scaling_factor;
                rect.width /= svg.scaling_factor;
                rect.height /= svg.scaling_factor;
            }
            recorder.UniteVisualRect(self.EnclosingRect(rect));
        }
        // A selected forced line break has no glyph run, but Chromium gives its
        // background the scaled font's space width (inline_cursor.cc:529-537).
        // Do not manufacture glyphs or decorations for it; retain the real
        // selection background before leaving the text-proper path.
        if glyph_runs.is_empty() && text_item_facts.2.is_none() {
            append_selection_background();
            return;
        }
        let apply_svg_transform = svg.as_ref().is_some_and(|svg| svg.has_transform);
        if apply_svg_transform {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
            let mut concat = DisplayItem {
                r#type: DisplayItemType::kConcat,
                phase,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            };
            concat.transform = RootSpaceTextTransform(self.node, self.fragment_data);
            self.context.borrow_mut().Append(concat, self.node);
        }
        if let Some(symbol) = text_item_facts.2 {
            if glyph_runs.is_empty() {
                panic!("symbol list marker has no shaped run");
            }
            let ascent = glyph_runs[0].baseline as i32;
            let two_thirds_ascent = ascent * 2 / 3;
            let bullet_width = (two_thirds_ascent + 1) / 2;
            let marker_top = 3 * (ascent - two_thirds_ascent) / 2;
            let unsnapped_x = self.PaintOffset().x
                + if text_item_facts.3 {
                    0.0
                } else {
                    1.0
                };
            let unsnapped_y = self.PaintOffset().y + marker_top as f64;
            let marker_origin = self.PixelSnappedOffset(Offset {
                x: unsnapped_x,
                y: unsnapped_y,
            });
            let marker_rect = PaintRect {
                x: marker_origin.x,
                y: marker_origin.y,
                width: bullet_width as f64,
                height: bullet_width as f64,
            };
            let mut marker = DisplayItem {
                r#type: DisplayItemType::kDrawEllipse,
                phase,
                node_id: fragment.ViewNodeId(),
                rect: marker_rect,
                color: if text_clip {
                    mask_color
                } else {
                    text_fill_color
                },
                ..Default::default()
            };
            if symbol == ListStyleType::kCircle {
                marker.r#type = DisplayItemType::kStrokeEllipse;
                marker.stroke_width = 1.0;
            } else if symbol == ListStyleType::kSquare {
                marker.r#type = DisplayItemType::kDrawRect;
            }
            if self.IsVisible(&marker_rect) {
                self.context.borrow_mut().Append(marker, self.node);
            }
            if apply_svg_transform {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            return;
        }
        let apply_text_fit = svg.is_none() && text_item_facts.1 != 1.0;
        let mut text_fit_origin = TextPaintOriginFor(self.node, self.fragment_data);
        if let Some(run) = glyph_runs.first() {
            // text_fragment_painter.cc:531-542 constructs text_origin at the
            // scaled primary-font ascent, i.e. the same baseline retained by
            // the glyph run, before ApplyTextFitScale uses it as the fixed point.
            text_fit_origin.y += run.baseline;
        }
        if apply_text_fit {
            AppendTextFitTransform(
                self.context,
                self.node,
                phase,
                text_item_facts.1,
                text_fit_origin,
                true,
            );
        }
        // text_fragment_painter.cc:69-103 reads the containing line box
        // through the InlineCursor once per text fragment.
        let text_line_geometry = fragment.ViewTextLineGeometry();
        // Blink: highlight_painter.cc:382-411,989-999. Resolve the two
        // selection edges across the whole fragment, including fallback runs.
        let glyph_selection = selection_range.map(|range| {
            SelectionGlyphRange::new(
                glyph_runs.iter().flat_map(|run| run.glyphs.iter()),
                range,
                fragment.ViewTextEnd().unwrap_or(range.1),
            )
        });
        let mut glyph_foregrounds = Vec::new();
        let mut block_caret_glyphs = Vec::new();
        let mut selection_glyph_shadows = Vec::new();
        let mut selection_glyph_foregrounds = Vec::new();
        for input_run in glyph_runs.iter() {
            let make_item = |glyphs: &Arc<Vec<PaintGlyph>>,
                             color: Color,
                             shadow_offset: Offset,
                             blur_radius: f64,
                             is_shadow: bool,
                             stroke_glyphs: bool| {
                let color = InvertColorIfNeededForFragment(
                    fragment,
                    color,
                    if text_item_facts.2.is_some() {
                        ElementRole::kListSymbol
                    } else {
                        ElementRole::kForeground
                    },
                );
                let mut origin = TextPaintOriginFor(self.node, self.fragment_data);
                let mut physical_box_offset = self.PaintOffset();
                let mut text_line_top = 0.0;
                if let Some((text_line_top_offset, _)) = text_line_geometry {
                    text_line_top = self.PaintOffset().y + text_line_top_offset;
                    // ComputePhysicalBoxGeometry rounds the physical line top,
                    // not the fragment-local export inputs. Recompute the
                    // delta after paint-tree offsets are accumulated so a
                    // half-pixel line top produces Chromium's integer text
                    // baseline (for example 23.5 + 0.5 + 15 = 40).
                    let snap_delta = (text_line_top + 0.5).floor() - text_line_top;
                    origin.y += snap_delta;
                    physical_box_offset.y += snap_delta;
                }
                let rect = PaintRect {
                    x: self.PaintOffset().x
                        + text_item_facts.4
                        + shadow_offset.x,
                    y: self.PaintOffset().y + shadow_offset.y,
                    width: fragment.ViewSize().width,
                    height: fragment.ViewSize().height,
                };
                let mut item = DisplayItem {
                    r#type: DisplayItemType::kDrawGlyphRun,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color,
                    shadow_offset,
                    blur_radius,
                    is_shadow,
                    stroke_glyphs,
                    font_face_index: input_run.font_face_index,
                    font_variations: input_run.font_variations.clone(),
                    font_size: input_run.font_size,
                    baseline: input_run.baseline,
                    text_line_top,
                    text_line_height: text_line_geometry.map_or(0.0, |(_, height)| height),
                    text_blob_origin: Offset {
                        x: origin.x + shadow_offset.x,
                        y: origin.y + input_run.baseline + shadow_offset.y,
                    },
                    horizontal: input_run.horizontal,
                    rtl: input_run.rtl,
                    synthetic_bold: input_run.synthetic_bold,
                    synthetic_italic: input_run.synthetic_italic,
                    font_smoothing: input_run.font_smoothing,
                    writing_mode: input_run.writing_mode,
                    glyphs: Arc::clone(glyphs),
                    ..Default::default()
                };
                if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_TRACE_FONT_BINDING").is_some()) }
                    && !is_shadow
                    && !stroke_glyphs
                    && item.text_blob_origin.y < 60.0
                    && (item.font_size - 14.0).abs() < 0.01
                {
                    eprintln!(
                        "FONT_PAINT_ORIGIN node={} paint=({:.4},{:.4}) blob=({:.4},{:.4}) baseline={:.4} line_top={:.4} line_height={:.4} smoothing={:?} variations={:?} glyphs={:?}",
                        fragment.ViewNodeId(),
                        self.PaintOffset().x,
                        self.PaintOffset().y,
                        item.text_blob_origin.x,
                        item.text_blob_origin.y,
                        item.baseline,
                        item.text_line_top,
                        item.text_line_height,
                        item.font_smoothing,
                        item.font_variations,
                        item.glyphs
                            .iter()
                            .map(|glyph| (glyph.id, glyph.offset.x, glyph.offset.y))
                            .collect::<Vec<_>>(),
                    );
                }
                if stroke_glyphs {
                    if svg.is_some() {
                        item.stroke_width = style_values::SvgStrokeWidth(style);
                        item.dash_intervals = style_values::SvgStrokeDashArray(style);
                        item.dash_offset = style_values::SvgStrokeDashOffset(style);
                        item.svg_line_cap = style_values::SvgStrokeLineCapValue(style);
                        item.svg_line_join = style_values::SvgStrokeLineJoinValue(style);
                        item.miter_limit = style_values::SvgStrokeMiterLimit(style);
                    } else {
                        item.stroke_width = f64::from(computed_style.TextStrokeWidth());
                    }
                }
                if input_run.writing_mode != WritingMode::kHorizontalTb {
                    item.transform = TextWritingModeTransform(
                        self.node,
                        input_run.writing_mode,
                        physical_box_offset,
                    );
                }
                // cc::PaintOp::GetBounds(DrawTextBlobOp) consumes blob ink,
                // independently of the containing decoration record's bound.
                // The resident FragmentItem supplies its ink overflow (or its
                // shaped glyph ink). Keep that proof only for the ordinary
                // untransformed fill path.
                if svg.is_none()
                    && (fragment.ViewSelfInkOverflow().is_some()
                        || fragment.ViewTextGlyphInk().is_some())
                    && !fragment.paint.IsTextCombine()
                    && text_item_facts.4 == 0.0
                    && input_run.writing_mode == WritingMode::kHorizontalTb
                    && !is_shadow
                    && !stroke_glyphs
                {
                    item.glyph_ink_rect = Some(FragmentVisualRect(self.node, self.fragment_data));
                }
                item
            };
            if let Some((_, color)) = block_caret_text {
                // kTextProperOnly: no shadows or decorations, and the same
                // glyph/ShapeResult owners as ordinary text. A cached whole
                // fragment blob is legal under the single-cell clip below.
                for component in SvgPaintOrder(computed_style) {
                    if component == SvgPaintComponent::kFill {
                        block_caret_glyphs.push(make_item(
                            &input_run.glyphs,
                            color,
                            Offset::default(),
                            0.0,
                            false,
                            false,
                        ));
                    } else if component == SvgPaintComponent::kStroke
                        && f64::from(computed_style.TextStrokeWidth()) > 0.0
                    {
                        block_caret_glyphs.push(make_item(
                            &input_run.glyphs,
                            color,
                            Offset::default(),
                            0.0,
                            false,
                            true,
                        ));
                    }
                }
            }
            for shadow in StyleTextShadows(computed_style).rev() {
                if text_clip || shadow.color.alpha <= 0.0 {
                    continue;
                }
                if shadow.inset
                    || shadow.spread != 0.0
                    || !shadow.offset.x.is_finite()
                    || !shadow.offset.y.is_finite()
                    || !shadow.blur_radius.is_finite()
                    || shadow.blur_radius < 0.0
                {
                    panic!("text shadow geometry is invalid");
                }
                let shadow_item = make_item(
                    &input_run.glyphs,
                    shadow.color,
                    shadow.offset,
                    shadow.blur_radius,
                    true,
                    false,
                );
                let mut bounds = shadow_item.rect;
                let blur_outset = 1.5 * shadow.blur_radius;
                bounds.x -= blur_outset;
                bounds.y -= blur_outset;
                bounds.width += 2.0 * blur_outset;
                bounds.height += 2.0 * blur_outset;
                let cull_bounds = if svg.is_some() {
                    FragmentVisualRect(self.node, self.fragment_data)
                } else {
                    bounds
                };
                if self.IsVisible(&cull_bounds) {
                    self.context.borrow_mut().Append(shadow_item, self.node);
                }
            }
            let rect = PaintRect {
                x: self.PaintOffset().x + text_item_facts.4,
                y: self.PaintOffset().y,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            };
            // SVG glyphs are positioned by a record-local textPath transform.
            // Their unrotated baseline box is not a visibility bound.
            let cull_bounds = if svg.is_some() {
                FragmentVisualRect(self.node, self.fragment_data)
            } else {
                rect
            };
            // Shadows above use the complete run. Text proper uses only
            // unselected glyphs, even when ::selection is transparent.
            let originating = match &glyph_selection {
                Some(range) => range.Originating(&input_run.glyphs),
                None => Some(Arc::clone(&input_run.glyphs)),
            };
            if let Some(glyphs) = originating.filter(|_| self.IsVisible(&cull_bounds)) {
                if text_clip {
                    // text_painter.cc:683-694: kTextClip forces every paint
                    // color opaque black, drops shadows and resets paint-order
                    // to normal while retaining the used stroke width.
                    glyph_foregrounds.push(make_item(
                        &glyphs,
                        mask_color,
                        Offset::default(),
                        0.0,
                        false,
                        false,
                    ));
                    let stroke_width = if svg.is_some() {
                        style_values::SvgStrokeWidth(style)
                    } else {
                        f64::from(computed_style.TextStrokeWidth())
                    };
                    if stroke_width > 0.0 {
                        glyph_foregrounds.push(make_item(
                            &glyphs,
                            mask_color,
                            Offset::default(),
                            0.0,
                            false,
                            true,
                        ));
                    }
                } else if svg.is_none() {
                    // GraphicsContext's text paint order follows the same
                    // ComputedStyle paint-order used by SVG text. The normal
                    // value is fill then stroke; do not reverse it merely
                    // because the two modes are separate display items here.
                    // TextPainter::UpdateGraphicsContext (text_painter.cc)
                    // keeps kTextModeFill and adds kTextModeStroke for any
                    // stroke width > 0 whatever the colors' alpha, and
                    // GraphicsContext::DrawTextPasses (graphics_context.cc)
                    // draws each pass without an alpha check, so a fully
                    // transparent fill or stroke still records its text blob
                    // (the chunk draws content, which counts toward
                    // PropertyTreeManager's conditional render surfaces).
                    for component in SvgPaintOrder(computed_style) {
                        if component == SvgPaintComponent::kFill {
                            glyph_foregrounds.push(make_item(
                                &glyphs,
                                text_fill_color,
                                Offset::default(),
                                0.0,
                                false,
                                false,
                            ));
                        } else if component == SvgPaintComponent::kStroke
                            && f64::from(computed_style.TextStrokeWidth()) > 0.0
                        {
                            glyph_foregrounds.push(make_item(
                                &glyphs,
                                text_stroke_color,
                                Offset::default(),
                                0.0,
                                false,
                                true,
                            ));
                        }
                    }
                } else {
                    for component in SvgPaintOrder(computed_style) {
                        if component == SvgPaintComponent::kFill
                            && (svg_fill_server.is_some_and(|server| {
                                !privacy_preserving || server.is_in_canvas_subtree
                            }) || svg_fill.is_some_and(|fill| fill.alpha > 0.0))
                        {
                            let mut item = make_item(
                                &glyphs,
                                svg_fill.unwrap_or_default(),
                                Offset::default(),
                                0.0,
                                false,
                                false,
                            );
                            if let Some(server) = svg_fill_server
                                .filter(|server| !privacy_preserving || server.is_in_canvas_subtree)
                            {
                                item.color = svg_fill.unwrap_or_default();
                                let shader = if let Some(context) = &svg_fill_context {
                                    crate::svg_context_paints::ResolveShader(
                                        context,
                                        self.DocumentResources(),
                                        privacy_preserving,
                                    )
                                    .expect("admitted context paint server")
                                } else {
                                    ResolvePaintShader(
                                        server,
                                        self.DocumentResources(),
                                        Offset {
                                            x: item.rect.x,
                                            y: item.rect.y,
                                        },
                                        Some(Size {
                                            width: item.rect.width,
                                            height: item.rect.height,
                                        }),
                                    )
                                };
                                let mut shader =
                                    PrivacyPreservingPaintServer(&shader, privacy_preserving)
                                        .expect("admitted SVG fill paint server");
                                if fragment.AutoDarkModePaused() {
                                    shader.apply_dark_mode = false;
                                }
                                item.paint_shader = Some(shader);
                            }
                            glyph_foregrounds.push(item);
                        } else if component == SvgPaintComponent::kStroke
                            && (svg_stroke_server.is_some_and(|server| {
                                !privacy_preserving || server.is_in_canvas_subtree
                            }) || svg_stroke.is_some_and(|stroke| stroke.alpha > 0.0))
                            && style_values::SvgStrokeWidth(style) > 0.0
                        {
                            let mut item = make_item(
                                &glyphs,
                                svg_stroke.unwrap_or_default(),
                                Offset::default(),
                                0.0,
                                false,
                                true,
                            );
                            if let Some(server) = svg_stroke_server
                                .filter(|server| !privacy_preserving || server.is_in_canvas_subtree)
                            {
                                item.color = svg_stroke.unwrap_or_default();
                                let shader = if let Some(context) = &svg_stroke_context {
                                    crate::svg_context_paints::ResolveShader(
                                        context,
                                        self.DocumentResources(),
                                        privacy_preserving,
                                    )
                                    .expect("admitted context paint server")
                                } else {
                                    ResolvePaintShader(
                                        server,
                                        self.DocumentResources(),
                                        Offset {
                                            x: item.rect.x,
                                            y: item.rect.y,
                                        },
                                        Some(Size {
                                            width: item.rect.width,
                                            height: item.rect.height,
                                        }),
                                    )
                                };
                                let mut shader =
                                    PrivacyPreservingPaintServer(&shader, privacy_preserving)
                                        .expect("admitted SVG stroke paint server");
                                if fragment.AutoDarkModePaused() {
                                    shader.apply_dark_mode = false;
                                }
                                item.paint_shader = Some(shader);
                            }
                            glyph_foregrounds.push(item);
                        }
                    }
                }
            }
            if let Some(selected_glyphs) = glyph_selection
                .as_ref()
                .and_then(|range| range.Selected(&input_run.glyphs))
            {
                for index in (0..selection_style.text_shadow_count()).rev() {
                    let shadow = selection_style.text_shadow(index);
                    if shadow.color.alpha <= 0.0 {
                        continue;
                    }
                    if shadow.inset
                        || shadow.spread != 0.0
                        || !shadow.offset.x.is_finite()
                        || !shadow.offset.y.is_finite()
                        || !shadow.blur_radius.is_finite()
                        || shadow.blur_radius < 0.0
                    {
                        panic!("selection text shadow geometry is invalid");
                    }
                    selection_glyph_shadows.push(make_item(
                        &selected_glyphs,
                        shadow.color,
                        shadow.offset,
                        shadow.blur_radius,
                        true,
                        false,
                    ));
                }
                for component in selection_style.svg_paint_order() {
                    if component == SvgPaintComponent::kFill
                        && selection_style.text_fill_color().alpha > 0.0
                    {
                        selection_glyph_foregrounds.push(make_item(
                            &selected_glyphs,
                            selection_style.text_fill_color(),
                            Offset::default(),
                            0.0,
                            false,
                            false,
                        ));
                    } else if component == SvgPaintComponent::kStroke
                        && selection_style.text_stroke_width() > 0.0
                        && selection_style.text_stroke_color().alpha > 0.0
                    {
                        let mut item = make_item(
                            &selected_glyphs,
                            selection_style.text_stroke_color(),
                            Offset::default(),
                            0.0,
                            false,
                            true,
                        );
                        item.stroke_width = selection_style.text_stroke_width();
                        selection_glyph_foregrounds.push(item);
                    }
                }
            }
        }
        if apply_text_fit {
            AppendTextFitTransform(
                self.context,
                self.node,
                phase,
                text_item_facts.1,
                text_fit_origin,
                false,
            );
        }
        if let Some(rect) = selection_rect {
            // HighlightPainter::PaintHighlightOverlays paints the originating
            // shadow first, then each highlight layer's background and shadow,
            // before any under/over decoration or text proper.
            append_selection_background();
            if apply_text_fit {
                AppendTextFitTransform(
                    self.context,
                    self.node,
                    phase,
                    text_item_facts.1,
                    text_fit_origin,
                    true,
                );
            }
            if !selection_glyph_shadows.is_empty() {
                let shadow_clip_rect = AdjustRectForShadow(
                    rect,
                    (0..selection_style.text_shadow_count())
                        .map(|index| selection_style.text_shadow(index)),
                );
                let mut context = self.context.borrow_mut();
                context.Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSave,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
                context.Append(
                    DisplayItem {
                        r#type: DisplayItemType::kClipRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: shadow_clip_rect,
                        ..Default::default()
                    },
                    self.node,
                );
                for item in selection_glyph_shadows {
                    context.Append(item, self.node);
                }
                context.Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            if apply_text_fit {
                AppendTextFitTransform(
                    self.context,
                    self.node,
                    phase,
                    text_item_facts.1,
                    text_fit_origin,
                    false,
                );
            }
        }
        let mut decoration_painter = TextDecorationPainter::new(
            self.node,
            self.context,
            phase,
            selection_rect,
            privacy_preserving,
        );
        decoration_painter.SetSvgContextPaints(paint_info.GetSvgContextPaints());
        decoration_painter.Begin(TextDecorationPhase::Originating);
        decoration_painter.PaintExceptLineThrough();
        if apply_text_fit {
            AppendTextFitTransform(
                self.context,
                self.node,
                phase,
                text_item_facts.1,
                text_fit_origin,
                true,
            );
        }
        let paint_glyphs = |items: Vec<DisplayItem>, clip: Option<(DisplayItemType, PaintRect)>| {
            let mut context = self.context.borrow_mut();
            let op = |r#type, rect| DisplayItem {
                r#type,
                phase,
                node_id: fragment.ViewNodeId(),
                rect,
                ..Default::default()
            };
            if let Some((kind, rect)) = clip {
                context.Append(op(DisplayItemType::kSave, PaintRect::default()), self.node);
                context.Append(op(kind, rect), self.node);
            }
            for item in items {
                context.Append(item, self.node);
            }
            if clip.is_some() {
                context.Append(op(DisplayItemType::kRestore, PaintRect::default()), self.node);
            }
        };
        // text_painter.cc:468-506. A cluster crossing an edge appears in
        // both passes. Keep only its unselected portion in the original color.
        let clip_out = selection_rect.filter(|_| {
            svg.is_none() && glyph_selection.as_ref().is_some_and(|range| range.partial)
        });
        paint_glyphs(
            glyph_foregrounds,
            clip_out.map(|rect| (DisplayItemType::kClipOutRect, rect)),
        );
        if fragment.ViewTextPaintTimingNonWhitespace() {
            self.context.borrow_mut().SetTextPainted();
        }
        if self
            .node
            .SourceCursor()
            .is_some_and(|source| !source.TextPaintShouldSkipDrawing())
        {
            self.context
                .borrow_mut()
                .NotifyTextPaint(FragmentVisualRect(self.node, self.fragment_data));
        }

        // Paint the selected part with its own fill, stroke and decorations.
        if let Some(rect) = selection_rect {
            if apply_text_fit {
                AppendTextFitTransform(
                    self.context,
                    self.node,
                    phase,
                    text_item_facts.1,
                    text_fit_origin,
                    false,
                );
            }
            let mut selection_decoration_painter = TextDecorationPainter::new(
                self.node,
                self.context,
                phase,
                Some(rect),
                privacy_preserving,
            );
            selection_decoration_painter.SetSvgContextPaints(paint_info.GetSvgContextPaints());
            selection_decoration_painter.Begin(TextDecorationPhase::Selection);
            selection_decoration_painter.PaintExceptLineThrough();
            if apply_text_fit {
                AppendTextFitTransform(
                    self.context,
                    self.node,
                    phase,
                    text_item_facts.1,
                    text_fit_origin,
                    true,
                );
            }
            if svg.is_some() {
                // highlight_painter.cc:961-972 accepts possible partial-
                // ligature overpaint for SVG because text transforms and
                // textPath geometry can invalidate a canvas-space clip.
                paint_glyphs(selection_glyph_foregrounds, None);
            } else {
                // highlight_painter.cc:973-986 inflates the text-proper clip by
                // ceil(stroke_width / 2). Decoration and background clips keep
                // the uninflated selection range.
                let source = PaintContext::TextSource(self.node);
                let item = source.and_then(|cursor| cursor.Cursor().InlineItem());
                let mut physical_box_offset = self.PaintOffset();
                // text_fragment_painter.cc:69-103 line-top snap.
                physical_box_offset.y +=
                    source.and_then(|cursor| cursor.TextLineSnapDelta()).unwrap_or(0.0);
                let highlight_rect = source
                    .and_then(|cursor| {
                        let range = selection_range.expect("selection rect has a logical range");
                        cursor.TextHighlightRangeRect(range.0, range.1)
                    })
                    .map(|local| PaintRect {
                        x: physical_box_offset.x + local.x,
                        y: physical_box_offset.y + local.y,
                        width: local.width,
                        height: local.height,
                    });
                let glyph_clip_rect = SelectionGlyphClipRect(
                    rect,
                    highlight_rect,
                    selection_style.text_stroke_width(),
                    selection_range.expect("selection rect has a logical range"),
                    fragment.ViewTextStart().zip(fragment.ViewTextEnd()),
                    fragment.ViewInkOverflow(),
                    item,
                    physical_box_offset,
                    fragment.ViewSize(),
                );
                paint_glyphs(
                    selection_glyph_foregrounds,
                    Some((DisplayItemType::kClipRect, glyph_clip_rect)),
                );
            }
            if apply_text_fit {
                AppendTextFitTransform(
                    self.context,
                    self.node,
                    phase,
                    text_item_facts.1,
                    text_fit_origin,
                    false,
                );
            }
            selection_decoration_painter.PaintOnlyLineThrough();
            if apply_text_fit {
                AppendTextFitTransform(
                    self.context,
                    self.node,
                    phase,
                    text_item_facts.1,
                    text_fit_origin,
                    true,
                );
            }
        }
        if apply_text_fit {
            AppendTextFitTransform(
                self.context,
                self.node,
                phase,
                text_item_facts.1,
                text_fit_origin,
                false,
            );
        }
        if !text_clip {
            let markers = self.context.borrow().document_composition_markers.clone();
            let control = fragment.paint.TextControlHost();
            let node_id = control.unwrap_or_else(|| fragment.ViewNodeId());
            let composition = control_caret.and_then(|state| state.composition);
            // StyleableMarkerPainter::PaintUnderline (styleable_marker_painter.cc:154-210).
            // Leave a gap between adjacent clauses, even for identical strokes.
            let paint_clause = |range: (u32, u32), stroke, thick: bool, color| {
                let Some(start) = fragment.ViewTextStart() else { return };
                let Some(end) = fragment.ViewTextEnd() else { return };
                let range = (range.0.max(start), range.1.min(end));
                if range.0 >= range.1 {
                    return;
                }
                let Some(mut rect) = range_rect(range, false) else { return };
                rect.x += 1.0;
                rect.width -= 2.0;
                if rect.width <= 0.0 {
                    return;
                }
                let zoom = f64::from(style.EffectiveZoom());
                let baseline = glyph_runs.first().map_or(0.0, |run| run.baseline.trunc());
                let height = if thick && rect.height.trunc() - baseline >= (2.0 * zoom).trunc() {
                    (2.0 * zoom).trunc()
                } else {
                    zoom.trunc()
                }.max(1.0);
                rect.y += rect.height.trunc() - height;
                rect.height = height;
                let item = DisplayItem {
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color,
                    ..Default::default()
                };
                for op in (self.painters.paint_composition_underline)(stroke, item) {
                    self.context.borrow_mut().Append(op, self.node);
                }
            };
            let mut has_clauses = false;
            for marker in markers.iter().filter(|m| m.node_id == node_id) {
                has_clauses = true;
                if let Some(stroke) = marker.underline {
                    let color = marker.underline_color.map_or(text_fill_color, style_values::ColorValue);
                    paint_clause((marker.start, marker.end), stroke, marker.thick, color);
                }
            }
            // Text controls without IME spans carry just the marked range.
            if !has_clauses && control.is_some() {
                if let Some(range) = composition {
                    paint_clause(range, foundation::StrokeStyle::kSolidStroke, false, text_fill_color);
                }
            }
        }
        decoration_painter.PaintOnlyLineThrough();
        // text_fragment_painter.cc:870-895. Our glyph ops retain their own
        // writing-mode transform, so clip the physical character cell before
        // those ops apply it (Blink's rotated context uses LineRelativeRect).
        if let Some((local, _)) = block_caret_text {
            let mut physical_offset = self.PaintOffset();
            if let Some(line_top) = fragment.ViewTextLineTopOffset() {
                let top = physical_offset.y + line_top;
                physical_offset.y += (top + 0.5).floor() - top;
            }
            let mut context = self.context.borrow_mut();
            context.Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
            context.Append(
                DisplayItem {
                    r#type: DisplayItemType::kClipRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: PaintRect {
                        x: physical_offset.x + local.x,
                        y: physical_offset.y + local.y,
                        width: local.width,
                        height: local.height,
                    },
                    ..Default::default()
                },
                self.node,
            );
            drop(context);
            if apply_text_fit {
                AppendTextFitTransform(
                    self.context,
                    self.node,
                    phase,
                    text_item_facts.1,
                    text_fit_origin,
                    true,
                );
            }
            for item in block_caret_glyphs {
                self.context.borrow_mut().Append(item, self.node);
            }
            if apply_text_fit {
                AppendTextFitTransform(
                    self.context,
                    self.node,
                    phase,
                    text_item_facts.1,
                    text_fit_origin,
                    false,
                );
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
        if apply_svg_transform {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
    }

    // cpp: core/paint/text_combine_painter.cc:116-160
    fn PaintTextCombineEmphasis(&self, phase: PaintPhase) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let text_combine = fragment.paint.TextCombine();
        let Some(emphasis) = text_combine
            .as_ref()
            .and_then(|combine| combine.emphasis.as_ref())
        else {
            return;
        };
        let color = if phase == PaintPhase::kTextClip {
            Color {
                red: 0.0,
                green: 0.0,
                blue: 0.0,
                alpha: 1.0,
            }
        } else if ShouldForceWhiteBackgroundForPrintEconomy(fragment) {
            TextColorForWhiteBackground(emphasis.color)
        } else {
            emphasis.color
        };
        let color = InvertColorIfNeededForFragment(
            fragment,
            color,
            ElementRole::kForeground,
        );
        let origin = Offset {
            x: self.PaintOffset().x + emphasis.origin.x,
            y: self.PaintOffset().y + emphasis.origin.y,
        };
        let rect = PaintRect {
            x: self.PaintOffset().x,
            y: self.PaintOffset().y,
            width: fragment.ViewSize().width,
            height: fragment.ViewSize().height,
        };
        for run in &emphasis.glyph_runs {
            let mut item = DisplayItem {
                r#type: DisplayItemType::kDrawGlyphRun,
                phase,
                node_id: fragment.ViewNodeId(),
                rect,
                color,
                font_face_index: run.font_face_index,
                font_variations: run.font_variations.clone(),
                font_size: run.font_size,
                text_blob_origin: origin,
                horizontal: run.horizontal,
                rtl: run.rtl,
                synthetic_bold: run.synthetic_bold,
                synthetic_italic: run.synthetic_italic,
                font_smoothing: run.font_smoothing,
                writing_mode: run.writing_mode,
                glyphs: Arc::clone(&run.glyphs),
                ..Default::default()
            };
            if fragment.paint.WritingMode() != WritingMode::kHorizontalTb {
                item.transform = TextWritingModeTransform(
                    self.node,
                    fragment.paint.WritingMode(),
                    self.PaintOffset(),
                );
            }
            self.context.borrow_mut().Append(item, self.node);
        }
    }

    /// OutlinePainter::PaintOutlineRects' focus-ring branch
    /// (outline_painter.cc:964-981,1020-1025) with GetFocusRingCornerRadii
    /// (764-812), PaintFocusRing (874-938), FocusRingOffset (60-75) and the
    /// two-ring widths (40-58). The inner ring is the outline color
    /// (FocusRingInnerColor, 862-872, with
    /// FocusRingRespectExplicitOutlineColorInDarkMode stable); the outer ring
    /// is white, or #101010 in a dark color scheme. Both rings are drawn
    /// with AutoDarkMode disabled.
    fn PaintFocusRing(
        &self,
        phase: PaintPhase,
        style: &ComputedStyle,
        outline_rects: &[PaintRect],
        inner_color: Color,
    ) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // Keep empty snapped rects for normal outlines, not for focus rings
        // (outline_painter.cc:966-978).
        let snapped: Vec<PaintRect> = outline_rects
            .iter()
            .map(|rect| self.PixelSnappedRect(rect))
            .filter(|rect| rect.width > 0.0 && rect.height > 0.0)
            .collect();
        if snapped.is_empty() {
            return;
        }
        let zoom = style.EffectiveZoom();
        let stroke_width = FocusRingStrokeWidth(zoom);
        let outer_ring_width = stroke_width / 3.0 * 2.0;
        let inner_ring_width = stroke_width / 3.0;
        // FocusRingOffset (outline_painter.cc:60-75); info.offset is the
        // style's outline-offset (LayoutObject::OutlineInfo::GetFromStyle).
        let max_inside_border_width = (zoom.floor()).max(1.0);
        let mut offset = *style.OutlineOffset() as i32;
        let min_border_width = style
            .BorderTopWidth()
            .min(style.BorderBottomWidth())
            .min(style.BorderLeftWidth())
            .min(style.BorderRightWidth());
        if min_border_width as f32 >= max_inside_border_width {
            offset = (offset as f32 - max_inside_border_width) as i32;
        }
        let radii = self.FocusRingCornerRadii(style, outline_rects[0], stroke_width);
        let outer_color = if style.DarkColorScheme() {
            Color {
                red: 16.0 / 255.0,
                green: 16.0 / 255.0,
                blue: 16.0 / 255.0,
                alpha: 1.0,
            }
        } else {
            Color {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
                alpha: 1.0,
            }
        };
        let outer_offset = offset + inner_ring_width.ceil() as i32;
        // visual_rect: the united rect outset by OutlineOutsetExtent
        // (outline_painter.cc:980-981,1058-1068).
        let extent = (outer_offset as f64 + outer_ring_width).max(0.0);
        let mut united = snapped[0];
        for rect in &snapped[1..] {
            united = UnionRects(&[united, *rect]);
        }
        let visual = PaintRect {
            x: united.x - extent,
            y: united.y - extent,
            width: united.width + 2.0 * extent,
            height: united.height + 2.0 * extent,
        };
        if !self.IsVisible(&visual) {
            return;
        }
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::PaintPhaseToDrawingType(phase),
            DecorationVisualRectFor(self.node, self.fragment_data),
        );
        let node_id = fragment.ViewNodeId();
        // The outer ring first, then the inner ring drawn with the outer
        // ring's width over it so no gap or AA seam shows (cc:929-937).
        self.PaintSingleFocusRing(phase, node_id, &snapped, outer_ring_width, outer_offset, &radii, outer_color);
        self.PaintSingleFocusRing(phase, node_id, &snapped, outer_ring_width, offset, &radii, inner_color);
    }

    /// GetFocusRingCornerRadii (outline_painter.cc:764-812).
    fn FocusRingCornerRadii(
        &self,
        style: &ComputedStyle,
        reference_border_rect: PaintRect,
        stroke_width: f64,
    ) -> PaintCornerRadii {
        use layout_style::style::appearance::AppearanceValue;
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // DefaultFocusRingCornerRadius: the focus ring stroke width.
        let default_radius = stroke_width;
        if style.HasBorderRadius()
            && ((style.HasEffectiveAppearance() && style.HasBaseEffectiveAppearance())
                || style.HasAuthorBorderRadius())
        {
            // ComputeCornerRadii (cc:205-212): the border radii outset by the
            // outline offset, then SetMinimumRadius(default).
            let offset = *style.OutlineOffset() as f64;
            let border_radii = ResolveCornerRadiiForStyle(
                style,
                &fragment.BorderSides(),
                Size {
                    width: reference_border_rect.width,
                    height: reference_border_rect.height,
                },
                Edges::default(),
            );
            let mut radii = ExpandCornerRadiiAxes(
                border_radii,
                offset,
                offset,
                Size {
                    width: (reference_border_rect.width + 2.0 * offset).max(0.0),
                    height: (reference_border_rect.height + 2.0 * offset).max(0.0),
                },
            );
            for corner in [
                &mut radii.top_left,
                &mut radii.top_right,
                &mut radii.bottom_right,
                &mut radii.bottom_left,
            ] {
                corner.x = corner.x.max(default_radius);
                corner.y = corner.y.max(default_radius);
            }
            return radii;
        }
        if !style.HasAuthorBorder() && style.HasEffectiveAppearance() {
            // NativeThemeBase::GetBorderRadiusForPart (native_theme_base.cc:
            // 115-129) through NativeTheme::AdjustBorderRadiusByZoom
            // (native_theme.cc:193-199).
            let zoom = style.EffectiveZoom() as f64;
            let radius = match style.EffectiveAppearance() {
                AppearanceValue::kCheckbox
                | AppearanceValue::kPushButton
                | AppearanceValue::kSquareButton
                | AppearanceValue::kButton
                | AppearanceValue::kTextField
                | AppearanceValue::kTextArea
                | AppearanceValue::kSearchField => Some((2.0 * zoom).floor().max(1.0)),
                AppearanceValue::kRadio => Some(
                    reference_border_rect
                        .width
                        .max(reference_border_rect.height)
                        * 0.5,
                ),
                _ => None,
            };
            if let Some(radius) = radius {
                return paint_artifact::contoured_border_geometry::UniformCornerRadii(radius);
            }
        }
        paint_artifact::contoured_border_geometry::UniformCornerRadii(default_radius)
    }

    /// PaintSingleFocusRing (outline_painter.cc:814-860) with
    /// GraphicsContext::DrawFocusRingRect / DrawFocusRingPath and
    /// DrawPlatformFocusRing (platform_focus_ring.cc:14-42): an
    /// anti-aliased stroke of the right-angle outline region
    /// (ComputeRightAnglePath, cc:85-102).
    #[allow(clippy::too_many_arguments)]
    fn PaintSingleFocusRing(
        &self,
        phase: PaintPhase,
        node_id: u64,
        rects: &[PaintRect],
        width: f64,
        offset: i32,
        radii: &PaintCornerRadii,
        color: Color,
    ) {
        // AdjustedOutlineOffset (cc:80-83): a negative offset never shrinks
        // a rect below half its size in each direction.
        let outset_rects: Vec<PaintRect> = rects
            .iter()
            .map(|rect| {
                let vertical = offset.max(-(rect.height as i32) / 2) as f64;
                let horizontal = offset.max(-(rect.width as i32) / 2) as f64;
                PaintRect {
                    x: rect.x - horizontal,
                    y: rect.y - vertical,
                    width: rect.width + 2.0 * horizontal,
                    height: rect.height + 2.0 * vertical,
                }
            })
            .filter(|rect| rect.width > 0.0 && rect.height > 0.0)
            .collect();
        if outset_rects.is_empty() {
            return;
        }
        let bounds = UnionRects(&outset_rects);
        let stroke_bounds = PaintRect {
            x: bounds.x - width,
            y: bounds.y - width,
            width: bounds.width + 2.0 * width,
            height: bounds.height + 2.0 * width,
        };
        // SkPath::isRect on the region boundary: one rect covers the union.
        let is_rect = outset_rects.iter().any(|rect| *rect == bounds);
        let (path, corner_radius) = if is_rect {
            // DrawFocusRingRect(SkRRect(FloatRoundedRect(rect, radii))):
            // SkRRect scales radii that do not fit the rect.
            let mut radii = *radii;
            let mut scale: f64 = 1.0;
            for (sum, side) in [
                (radii.top_left.x + radii.top_right.x, bounds.width),
                (radii.bottom_left.x + radii.bottom_right.x, bounds.width),
                (radii.top_left.y + radii.bottom_left.y, bounds.height),
                (radii.top_right.y + radii.bottom_right.y, bounds.height),
            ] {
                if sum > side && sum > 0.0 {
                    scale = scale.min(side / sum);
                }
            }
            if scale < 1.0 {
                for corner in [
                    &mut radii.top_left,
                    &mut radii.top_right,
                    &mut radii.bottom_right,
                    &mut radii.bottom_left,
                ] {
                    corner.x *= scale;
                    corner.y *= scale;
                }
            }
            (
                paint_artifact::contoured_border_geometry::ConicRoundedRectPath(&bounds, &radii),
                0.0,
            )
        } else {
            // DrawFocusRingPath(path, color, width, corner_radius): the
            // uniform radius becomes the platform corner path effect.
            // Non-uniform radii (AddCornerRadiiToPath) use the top-left one.
            let mut path = Vec::new();
            AppendUnionBoundary(&outset_rects, &mut path);
            (path, radii.top_left.x)
        };
        if path.is_empty() {
            return;
        }
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kStrokePath,
                phase,
                node_id,
                rect: stroke_bounds,
                path,
                color,
                stroke_width: width,
                corner_radius,
                antialias: true,
                ..Default::default()
            },
            self.node,
        );
    }

    // Source: core/paint/image_painter.cc:66-115 and
    // core/html/html_area_element.cc:111-191.
    fn PaintAreaElementFocusRing(&self) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        if fragment.paint.IsPrinting() {
            return;
        }
        let Some(area) = fragment.paint.FocusedImageMapArea() else {
            return;
        };
        if !area.has_outline || !area.outline_style_is_auto {
            return;
        }
        let path = ImageMapAreaPath(
            &area,
            PaintRect {
                x: self.PaintOffset().x,
                y: self.PaintOffset().y,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            },
            fragment.paint.EffectiveZoom() as f64,
        );
        if path.is_empty() {
            return;
        }
        if DrawingRecorder::UseCachedDrawingIfPossible(
            self.context,
            self.node,
            DisplayItemIdType::kImageAreaFocusRing,
        ) {
            return;
        }
        let content_box = self.PixelSnappedRect(&PaintRect {
            x: self.PaintOffset().x + fragment.Borders().left + fragment.Padding().left,
            y: self.PaintOffset().y + fragment.Borders().top + fragment.Padding().top,
            width: fragment.ViewContentSize().width,
            height: fragment.ViewContentSize().height,
        });
        if content_box.width <= 0.0
            || content_box.height <= 0.0
            || !self.IsVisible(&content_box)
        {
            return;
        }
        // BoxDrawingRecorder uses the LayoutImage's source visual overflow.
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::kImageAreaFocusRing,
            DecorationVisualRectFor(self.node, self.fragment_data),
        );
        let phase = PaintPhase::kOutline;
        let node_id = fragment.ViewNodeId();
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kSave,
                phase,
                node_id,
                ..Default::default()
            },
            self.node,
        );
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kClipRect,
                phase,
                node_id,
                rect: content_box,
                antialias: false,
                ..Default::default()
            },
            self.node,
        );
        let stroke_width = FocusRingStrokeWidth(area.effective_zoom);
        let color = InvertColorIfNeededForFragment(
            fragment,
            area.outline_color,
            ElementRole::kBackground,
        );
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kStrokePath,
                phase,
                node_id,
                rect: content_box,
                path,
                even_odd: area.shape == ImageMapAreaShape::kPoly,
                color,
                stroke_width,
                corner_radius: stroke_width,
                antialias: true,
                ..Default::default()
            },
            self.node,
        );
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase,
                node_id,
                ..Default::default()
            },
            self.node,
        );
    }

    // cpp: core/paint/replaced_painter.cc:213-269
    fn PaintReplacedSelection(&self, paint_info: &PaintInfo<'_, '_>) {
        if paint_info.phase != PaintPhase::kForeground {
            return;
        }
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        if fragment.paint.IsPrinting()
            || fragment.paint.ReplacedSelectionState() == SelectionState::kNone
            || !fragment.pre_paint_invalidation.can_be_selection_leaf
        {
            return;
        }
        let Some(local_rect) = fragment.paint.ReplacedLocalSelectionVisualRect() else {
            return;
        };
        let selection_rect = PaintRect {
            x: self.PaintOffset().x + local_rect.offset.x,
            y: self.PaintOffset().y + local_rect.offset.y,
            width: local_rect.size.width,
            height: local_rect.size.height,
        };
        if selection_rect.is_empty() {
            return;
        }

        // Declare this before the DrawingRecorder so cached and freshly
        // recorded selection tints both publish handle metadata after the
        // selected drawing closes.
        let _selection_bounds = self.context.borrow().selection_handles_visible.then(|| {
            SelectionBoundsRecorder::new(
                fragment.paint.ReplacedSelectionState(),
                selection_rect,
                self.context,
                fragment.paint.Direction(),
                fragment.paint.WritingMode(),
            )
        });
        if DrawingRecorder::UseCachedDrawingIfPossible(
            self.context,
            self.node,
            DisplayItemIdType::kSelectionTint,
        ) {
            return;
        }
        let selection_rect = self.PixelSnappedRect(&selection_rect);
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::kSelectionTint,
            selection_rect,
        );
        let color = InvertColorIfNeededForFragment(
            fragment,
            // HighlightStyleUtils::HighlightBackgroundColor over the
            // replaced object's live style (replaced_painter.cc
            // PaintSelectionTint path).
            layout::result::SelectionPaintingStyle::new(FragmentStyle(fragment), fragment.paint.TextTheme())
                .background_color(),
            ElementRole::kBackground,
        );
        if color.alpha <= 0.0 || selection_rect.is_empty() {
            return;
        }
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawRect,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                rect: selection_rect,
                color,
                ..Default::default()
            },
            self.node,
        );
    }

    // cpp: core/paint/image_painter.cc:117-120
    fn PaintReplaced(&self, paint_info: &PaintInfo<'_, '_>) {
        let phase = paint_info.phase;
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // cpp: core/layout/layout_image.cc:293-299
        if fragment.paint.ChildPaintBlockedByDisplayLock() {
            return;
        }
        let style = &fragment.paint;
        // ImagePainter::PaintIntoRect reads the LayoutImage's StyleRef()
        // (image_painter.cc:203-300).
        let computed_style = FragmentStyle(fragment);
        let content_box = PaintRect {
            x: self.PaintOffset().x + fragment.Borders().left + fragment.Padding().left,
            y: self.PaintOffset().y + fragment.Borders().top + fragment.Padding().top,
            width: fragment.ViewContentSize().width,
            height: fragment.ViewContentSize().height,
        };
        if content_box.width <= 0.0 || content_box.height <= 0.0 {
            return;
        }
        // Source: core/paint/image_painter.cc:138-145. LayoutReplaced owns
        // object-fit/object-position resolution. Paint consumes its retained
        // ReplacedContentRect and never recomputes that geometry from style or
        // resource dimensions.
        let replaced_content = fragment
            .ReplacedContent()
            .expect("replaced paint fragment has source replaced-content geometry");
        let paint_rect = PaintRect {
            x: self.PaintOffset().x + replaced_content.offset.x,
            y: self.PaintOffset().y + replaced_content.offset.y,
            width: replaced_content.size.width,
            height: replaced_content.size.height,
        };
        let clips_to_content_box = replaced_content.clips_to_content_box;
        let base_visual_rect = if clips_to_content_box {
            content_box
        } else {
            paint_rect
        };
        if let Some(shader) = fragment.DocumentStyleResources().replaced_image_shader {
            let destination = self.PixelSnappedRect(&paint_rect);
            let visual_rect = if clips_to_content_box {
                destination.intersection(self.PixelSnappedRect(&content_box))
            } else {
                destination
            };
            let painted_rect_changed = UpdateImagePaintedRect(self.node, base_visual_rect);
            if destination.width <= 0.0
                || destination.height <= 0.0
                || visual_rect.width <= 0.0
                || visual_rect.height <= 0.0
                || !self.IsVisible(&visual_rect)
            {
                return;
            }
            if UseCachedImageDrawingIfPossible(self.context, self.node, phase, painted_rect_changed)
            {
                return;
            }
            let _drawing = DrawingRecorder::new(
                self.context,
                self.node,
                DisplayItemIdType::PaintPhaseToDrawingType(phase),
                self.EnclosingRect(base_visual_rect),
            );
            if visual_rect != destination {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSave,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kClipRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: visual_rect,
                        ..Default::default()
                    },
                    self.node,
                );
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawGradientRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: destination,
                    tile_rect: destination,
                    paint_shader: Some(ResolvePaintShader(
                        shader,
                        self.DocumentResources(),
                        Offset {
                            x: destination.x,
                            y: destination.y,
                        },
                        Some(Size {
                            width: destination.width,
                            height: destination.height,
                        }),
                    )),
                    ..Default::default()
                },
                self.node,
            );
            if visual_rect != destination {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            return;
        }
        // Source: image_painter.cc:121-136. HasImage() is a paint-time
        // resource query, not merely the presence of a retained resource id.
        // A failed, evicted or malformed frame therefore takes Chromium's
        // missing-image placeholder branch as well.
        let Some((id, image)) = fragment
            .DocumentStyleResources()
            .image_resource_id
            .and_then(|id| FindAvailableReplacedImage(self.node, id).map(|image| (id, image)))
        else {
            if !fragment.paint.ReplacedIsImage() {
                return;
            }
            // cpp: core/paint/image_painter.cc:130-132. A selection drag
            // snapshot must not manufacture the missing-image placeholder;
            // the dedicated paint phase is already preserved by paint_walk.
            if phase == PaintPhase::kSelectionDragImage {
                return;
            }
            // Chromium ImagePainter paints a one-pixel placeholder when a
            // LayoutImage has no decoded image. Layout exports the source
            // LayoutImage identity because NodeKind::kReplaced also includes
            // canvas/video/embedded content.
            // cpp: core/paint/image_painter.cc:121-136,184-195
            if let Some(outline_rect) = MissingImagePlaceholderRect(
                fragment.paint.ReplacedIsImage(),
                content_box,
                self.PixelSnappedRect(&content_box),
            ) {
                let painted_rect_changed = UpdateImagePaintedRect(self.node, base_visual_rect);
                if self.IsVisible(&outline_rect) {
                    if UseCachedImageDrawingIfPossible(
                        self.context,
                        self.node,
                        phase,
                        painted_rect_changed,
                    ) {
                        return;
                    }
                    let _drawing = DrawingRecorder::new(
                        self.context,
                        self.node,
                        DisplayItemIdType::PaintPhaseToDrawingType(phase),
                        self.EnclosingRect(base_visual_rect),
                    );
                    let color = InvertColorIfNeededForFragment(
                        fragment,
                        Color {
                            red: 211.0 / 255.0,
                            green: 211.0 / 255.0,
                            blue: 211.0 / 255.0,
                            alpha: 1.0,
                        },
                        ElementRole::kBorder,
                    );
                    self.context.borrow_mut().Append(
                        DisplayItem {
                            r#type: DisplayItemType::kStrokeRect,
                            phase,
                            node_id: fragment.ViewNodeId(),
                            rect: outline_rect,
                            color,
                            line_style: BorderLineStyle::kSolid,
                            stroke_width: 1.0,
                            ..Default::default()
                        },
                        self.node,
                    );
                }
            }
            return;
        };
        // Source: image_painter.cc:126-129. Privacy-preserving subtree paint
        // must not expose pixels from a tainted cross-origin response.
        if paint_info.IsPrivacyPreserving() && !image.is_cors_same_origin {
            return;
        }
        // cpp: core/paint/image_painter.cc:203-218. The resource snapshot is
        // immutable for this paint pass, so the HasImage/GetImage checks above
        // share one validated value rather than fabricating a second lookup.
        let image_orientation = if computed_style.ImageOrientation()
            == foundation::RespectImageOrientationEnum::kRespectImageOrientation
        {
            image.orientation
        } else {
            image_resource::ImageOrientation::kDefault
        };
        let (source_width, source_height) =
            image_orientation.oriented_size(f64::from(image.width), f64::from(image.height));
        let mut destination = paint_rect;
        let mut source = PaintRect {
            x: 0.0,
            y: 0.0,
            width: source_width,
            height: source_height,
        };
        if destination.width <= 0.0 || destination.height <= 0.0 {
            return;
        }
        let document_image_container_key = ResolveDocumentImageContainerKey(
            image,
            Size {
                width: destination.width,
                height: destination.height,
            },
            f64::from(style.EffectiveZoom()),
            self.DocumentResources(),
            (!computed_style.ColorSchemeFlagsIsNormal()).then_some(u8::from(matches!(
                computed_style.UsedColorScheme(),
                layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
            ))),
        );
        let mut visual_rect = base_visual_rect;
        visual_rect = SvgSpriteVisualRect(
            image,
            visual_rect,
            FragmentSelfCullRect(self.node, self.fragment_data),
        );
        let painted_rect_changed = UpdateImagePaintedRect(self.node, visual_rect);
        if visual_rect.width <= 0.0
            || visual_rect.height <= 0.0
            || !self.IsVisible(&visual_rect)
        {
            return;
        }
        destination = self.PixelSnappedRect(&destination);
        if destination.width <= 0.0 || destination.height <= 0.0 {
            return;
        }
        if UseCachedImageDrawingIfPossible(self.context, self.node, phase, painted_rect_changed) {
            return;
        }
        // cpp: core/paint/image_painter.cc:175-183. Animated pixels can change
        // before invalidation reaches Paint. Under-invalidation diagnostics
        // therefore repaint them but keep the new display item uncacheable.
        let skip_animated_image_cache = self
            .context
            .borrow()
            .PaintUnderInvalidationCheckingEnabled()
            && image.MaybeAnimated();
        let _cache_skipper =
            skip_animated_image_cache.then(|| DisplayItemCacheSkipper::new(self.context));
        // ImagePainter::PaintIntoRect records the replaced foreground as one
        // drawing, independently of the image sampling/cropping commands.
        // Source: core/paint/image_painter.cc:198-200.
        let _drawing = DrawingRecorder::new(
            self.context,
            self.node,
            DisplayItemIdType::PaintPhaseToDrawingType(phase),
            self.EnclosingRect(visual_rect),
        );
        let snapped_visual_rect = self.PixelSnappedRect(&visual_rect);
        let needs_clipping = destination.x < snapped_visual_rect.x
            || destination.y < snapped_visual_rect.y
            || destination.x + destination.width
                > snapped_visual_rect.x + snapped_visual_rect.width
            || destination.y + destination.height
                > snapped_visual_rect.y + snapped_visual_rect.height;
        if needs_clipping {
            let clipped_left = destination.x.max(snapped_visual_rect.x);
            let clipped_top = destination.y.max(snapped_visual_rect.y);
            let clipped_right = (destination.x + destination.width)
                .min(snapped_visual_rect.x + snapped_visual_rect.width);
            let clipped_bottom = (destination.y + destination.height)
                .min(snapped_visual_rect.y + snapped_visual_rect.height);
            if clipped_right <= clipped_left || clipped_bottom <= clipped_top {
                return;
            }
            if clipped_left != destination.x
                || clipped_top != destination.y
                || clipped_right != destination.x + destination.width
                || clipped_bottom != destination.y + destination.height
            {
                let source_scale_x = source.width / destination.width;
                let source_scale_y = source.height / destination.height;
                source.x += (clipped_left - destination.x) * source_scale_x;
                source.y += (clipped_top - destination.y) * source_scale_y;
                source.width = (clipped_right - clipped_left) * source_scale_x;
                source.height = (clipped_bottom - clipped_top) * source_scale_y;
                destination = PaintRect {
                    x: clipped_left,
                    y: clipped_top,
                    width: clipped_right - clipped_left,
                    height: clipped_bottom - clipped_top,
                };
            }
        }
        if !self.IsVisible(&destination) {
            return;
        }
        // cpp: core/paint/image_painter.cc:246-249. Keep the DevTools event at
        // the final DrawImage boundary, after source clipping and orientation
        // have resolved the exact rectangles submitted to the display list.
        use browser_tracing::timeline as tl;
        let _image = tl::span(tl::DETAIL, "PaintImage", &|| {
            let mut data = tl::json!({"frame":tl::frame().id.to_string(),"nodeId":fragment.ViewNodeId(),
                "srcWidth":source.width,"srcHeight":source.height,"isCSS":false,
                "x":destination.x,"y":destination.y,"width":destination.width,"height":destination.height});
            if let Some(name) = fragment.paint.PaintNodeName() { data["nodeName"] = name.into(); }
            tl::json!({"data":data})
        });
        let image_decoding_mode = ImageDecodingModeForPainting(fragment, image);
        let use_dark_mode_for_image = GetImageAutoDarkModeForStyle(
            computed_style,
            self.DocumentResources()
                .map_or(1.0, |resources| resources.layout_zoom_factor),
            destination,
            source,
            ElementRole::kBackground,
        )
        .ShouldUseRasterDarkMode();
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kDrawImageRect,
                phase,
                node_id: fragment.ViewNodeId(),
                // cpp: core/paint/image_painter.cc:277-278
                rect: destination,
                source_rect: source,
                resource_id: id,
                image_interpolation_quality: computed_style.GetInterpolationQuality(),
                dynamic_range_limit: *computed_style.GetDynamicRangeLimit(),
                image_decoding_mode,
                image_orientation,
                use_dark_mode_for_image,
                document_image_container_key,
                ..Default::default()
            },
            self.node,
        );
        // cpp: core/paint/image_painter.cc PaintIntoRect's
        // PaintTimingDetector::NotifyImagePaint and the image's contentful
        // paint (PaintController::SetImagePainted), at the pixel-snapped
        // destination rect.
        self.context.borrow_mut().NotifyImagePaint(
            self.node,
            fragment.ViewNodeId(),
            fragment
                .GetLayoutObject()
                .map_or(0, |object| object.PaintTimingIdentity()),
            id,
            destination,
            (f64::from(image.width), f64::from(image.height)),
        );
    }

    fn PaintOutline(&self, phase: PaintPhase) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // OutlinePainter reads the outline from the fragment's style
        // (outline_painter.cc PaintOutlineRects: style.OutlineStyle(),
        // style.OutlineWidth(), style.OutlineOffset(),
        // style.VisitedDependentColor(GetCSSPropertyOutlineColor())).
        let style = FragmentStyle(fragment);
        let outline_style = StyleOutlineStyle(style);
        let css_outline_width = StyleOutlineWidth(style);
        let css_outline_offset = *style.OutlineOffset() as f64;
        let css_outline_color = StyleVisitedColor(style, ColorLonghand::kOutlineColor);
        // BoxFragmentPainter::PaintObject tests HasPaintedOutline(style, node)
        // before FragmentPainter::PaintOutline reads any outline geometry
        // (box_fragment_painter.cc:953-957). Without a focus ring or a
        // painted CSS outline nothing below records, so the outline colour
        // and the exported self-outline rects are not read.
        // outline-style: auto (stored as dotted plus OutlineStyleIsAuto,
        // css_identifier_value_mappings.h:96-110) is a focus ring, painted
        // only by OutlinePainter::PaintOutlineRects' PaintFocusRing branch
        // (outline_painter.cc:1020-1025), never as a dotted CSS outline.
        let outline_is_auto = style.OutlineStyleIsAuto() && style.HasOutline();
        if !self.node.paints_outline()
            || (!outline_is_auto
                && !(css_outline_width > 0.0
                    && css_outline_color.alpha > 0.0
                    && outline_style != BorderLineStyle::kNone))
        {
            return;
        }
        let outline_color =
            InvertColorIfNeededForFragment(fragment, css_outline_color, ElementRole::kBackground);
        let self_outline_data = fragment.SelfOutlineRects(style);
        let self_outline = self_outline_data.as_ref();
        let exported_outline_rects = if self.node.outline_rects().is_empty() {
            self_outline
                .map(|outline| {
                    outline
                        .rects
                        .iter()
                        .map(|rect| PaintRect {
                            x: self.PaintOffset().x + rect.offset.x,
                            y: self.PaintOffset().y + rect.offset.y,
                            width: rect.size.width,
                            height: rect.size.height,
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let outline_rects = if self.node.outline_rects().is_empty() {
            exported_outline_rects.as_slice()
        } else {
            self.node.outline_rects()
        };
        let exact_outline_is_empty = self_outline.is_some() && outline_rects.is_empty();
        let outline_width = self_outline
            .map(|outline| outline.width)
            .unwrap_or_else(|| css_outline_width);
        let outline_offset = self_outline
            .map(|outline| outline.offset)
            .unwrap_or_else(|| css_outline_offset);
        if outline_is_auto {
            self.PaintFocusRing(phase, style, outline_rects, css_outline_color);
            return;
        }
        let has_css_outline = self.node.paints_outline()
            && !exact_outline_is_empty
            && css_outline_width > 0.0
            && css_outline_color.alpha > 0.0
            && outline_style != BorderLineStyle::kNone;
        let has_outline = has_css_outline;
        // OutlinePainter::PaintOutlineRects has a single phase recorder for
        // the united outline, including outlines of multiline inline boxes.
        // Official core/paint/outline_painter.cc:998.
        let _drawing = has_outline.then(|| {
            DrawingRecorder::new(
                self.context,
                self.node,
                DisplayItemIdType::PaintPhaseToDrawingType(phase),
                DecorationVisualRectFor(self.node, self.fragment_data),
            )
        });
        if !has_css_outline {
            return;
        }
        if !outline_width.is_finite() || !outline_offset.is_finite() {
            panic!("outline geometry is invalid");
        }
        if outline_rects.len() > 1 {
            let expanded_rects = |additional_outset: f64| {
                let mut rects = Vec::with_capacity(outline_rects.len());
                for source in outline_rects {
                    let horizontal_offset = outline_offset.max(-source.width / 2.0);
                    let vertical_offset = outline_offset.max(-source.height / 2.0);
                    rects.push(ExpandedOutlineRect(
                        source,
                        horizontal_offset + additional_outset,
                        vertical_offset + additional_outset,
                    ));
                }
                rects
            };
            let outer_rects = expanded_rects(outline_width);
            let bounds = UnionRects(&outer_rects);
            if !self.IsVisible(&bounds) {
                return;
            }
            let mut outline = DisplayItem {
                phase,
                node_id: fragment.ViewNodeId(),
                rect: bounds,
                color: outline_color,
                line_style: outline_style,
                ..Default::default()
            };
            if matches!(
                outline_style,
                BorderLineStyle::kDashed | BorderLineStyle::kDotted
            ) {
                outline.r#type = DisplayItemType::kStrokePath;
                outline.stroke_width = outline_width;
                AppendUnionBoundary(&expanded_rects(outline_width / 2.0), &mut outline.path);
                if outline_style == BorderLineStyle::kDashed {
                    outline.dash_intervals = vec![3.0 * outline_width, 3.0 * outline_width];
                } else {
                    outline.dash_intervals = vec![0.0, 2.0 * outline_width];
                    outline.round_cap = true;
                }
            } else {
                outline.r#type = DisplayItemType::kDrawPath;
                outline.even_odd = true;
                AppendUnionBoundary(&outer_rects, &mut outline.path);
                if outline_style == BorderLineStyle::kDouble && outline_width > 2.0 {
                    let third = (outline_width / 3.0).round();
                    AppendUnionBoundary(&expanded_rects(outline_width - third), &mut outline.path);
                    AppendUnionBoundary(&expanded_rects(third), &mut outline.path);
                }
                AppendUnionBoundary(&expanded_rects(0.0), &mut outline.path);
            }
            if !outline.path.is_empty() {
                self.context.borrow_mut().Append(outline, self.node);
            }
            return;
        }
        let source_box = outline_rects.first().copied().unwrap_or(PaintRect {
            x: self.PaintOffset().x,
            y: self.PaintOffset().y,
            width: fragment.ViewSize().width,
            height: fragment.ViewSize().height,
        });
        let horizontal_offset = outline_offset.max(-source_box.width / 2.0);
        let vertical_offset = outline_offset.max(-source_box.height / 2.0);
        let center_outset_x = horizontal_offset + outline_width / 2.0;
        let center_outset_y = vertical_offset + outline_width / 2.0;
        let rect = ExpandedOutlineRect(&source_box, center_outset_x, center_outset_y);
        let outer_bounds = ExpandedOutlineRect(
            &source_box,
            horizontal_offset + outline_width,
            vertical_offset + outline_width,
        );
        if !self.IsVisible(&outer_bounds) {
            return;
        }
        let border_radii = ResolveCornerRadiiForStyle(
            style,
            &fragment.BorderSides(),
            Size {
                width: source_box.width,
                height: source_box.height,
            },
            Edges::default(),
        );
        if outline_style == BorderLineStyle::kDouble && outline_width > 2.0 {
            let third = (outline_width / 3.0).round();
            let append_ring = |outer_additional: f64, inner_additional: f64| {
                let outer = ExpandedOutlineRect(
                    &source_box,
                    horizontal_offset + outer_additional,
                    vertical_offset + outer_additional,
                );
                let inner = ExpandedOutlineRect(
                    &source_box,
                    horizontal_offset + inner_additional,
                    vertical_offset + inner_additional,
                );
                let outer_radii = ExpandCornerRadiiAxes(
                    border_radii,
                    horizontal_offset + outer_additional,
                    vertical_offset + outer_additional,
                    Size {
                        width: outer.width,
                        height: outer.height,
                    },
                );
                let inner_radii = ExpandCornerRadiiAxes(
                    border_radii,
                    horizontal_offset + inner_additional,
                    vertical_offset + inner_additional,
                    Size {
                        width: inner.width,
                        height: inner.height,
                    },
                );
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kDrawDoubleRoundedRect,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        rect: outer,
                        inner_rect: inner,
                        color: outline_color,
                        line_style: BorderLineStyle::kDouble,
                        corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &outer_radii,
                        ),
                        inner_corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                            &inner_radii,
                        ),
                        corner_radii: outer_radii,
                        inner_corner_radii: inner_radii,
                        ..Default::default()
                    },
                    self.node,
                );
            };
            append_ring(outline_width, outline_width - third);
            append_ring(third, 0.0);
            return;
        }
        if outline_style == BorderLineStyle::kSolid {
            // BoxBorderPainter::PaintSingleRectOutline (outline_painter.cc:
            // 1027-1034): the outline is painted as a border box whose outer
            // rect is the outline rect outset by offset + width, pixel
            // snapped (ContouredBorderGeometry::PixelSnappedContouredBorder),
            // with the inner edge the snapped outer rect inset by the
            // (integer) outline width; a solid border fills that ring.
            let outer = self.PixelSnappedRect(&ExpandedOutlineRect(
                &source_box,
                horizontal_offset + outline_width,
                vertical_offset + outline_width,
            ));
            let inner = PaintRect {
                x: outer.x + outline_width,
                y: outer.y + outline_width,
                width: (outer.width - 2.0 * outline_width).max(0.0),
                height: (outer.height - 2.0 * outline_width).max(0.0),
            };
            let outer_radii = ExpandCornerRadiiAxes(
                border_radii,
                horizontal_offset + outline_width,
                vertical_offset + outline_width,
                Size {
                    width: outer.width,
                    height: outer.height,
                },
            );
            let inner_radii = ExpandCornerRadiiAxes(
                border_radii,
                horizontal_offset,
                vertical_offset,
                Size {
                    width: inner.width,
                    height: inner.height,
                },
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kDrawDoubleRoundedRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: outer,
                    inner_rect: inner,
                    color: outline_color,
                    line_style: BorderLineStyle::kSolid,
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &outer_radii,
                    ),
                    inner_corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &inner_radii,
                    ),
                    corner_radii: outer_radii,
                    inner_corner_radii: inner_radii,
                    antialias: true,
                    ..Default::default()
                },
                self.node,
            );
            return;
        }
        let outline_radii = ExpandCornerRadiiAxes(
            border_radii,
            center_outset_x,
            center_outset_y,
            Size {
                width: rect.width,
                height: rect.height,
            },
        );
        let mut outline = DisplayItem {
            r#type: DisplayItemType::kStrokeRect,
            phase,
            node_id: fragment.ViewNodeId(),
            rect,
            color: outline_color,
            line_style: outline_style,
            stroke_width: outline_width,
            corner_radius: crate::contoured_border_geometry::UniformCornerRadius(&outline_radii),
            corner_radii: outline_radii,
            ..Default::default()
        };
        if outline_style == BorderLineStyle::kDashed {
            outline.dash_intervals = vec![3.0 * outline_width, 3.0 * outline_width];
        } else if outline_style == BorderLineStyle::kDotted {
            outline.dash_intervals = vec![0.0, 2.0 * outline_width];
            outline.round_cap = true;
        }
        if matches!(
            outline_style,
            BorderLineStyle::kDashed | BorderLineStyle::kDotted
        ) && border_radii.HasRadius()
        {
            let outer_outset_x = horizontal_offset + outline_width;
            let outer_outset_y = vertical_offset + outline_width;
            let half_used_width = (outline_width * 0.5) as i32;
            let stroked_outset_x = outer_outset_x - half_used_width as f64;
            let stroked_outset_y = outer_outset_y - half_used_width as f64;
            let snapped_border = self.PixelSnappedRect(&source_box);
            let snapped_border_radii = ResolveCornerRadiiForStyle(
                style,
                &fragment.BorderSides(),
                Size {
                    width: snapped_border.width,
                    height: snapped_border.height,
                },
                Edges::default(),
            );
            outline.rect = self.PixelSnappedRect(&ExpandedOutlineRect(
                &source_box,
                stroked_outset_x,
                stroked_outset_y,
            ));
            outline.corner_radii = ExpandCornerRadiiAxes(
                snapped_border_radii,
                stroked_outset_x,
                stroked_outset_y,
                Size {
                    width: outline.rect.width,
                    height: outline.rect.height,
                },
            );
            outline.corner_radius =
                crate::contoured_border_geometry::UniformCornerRadius(&outline.corner_radii);
            let outer_clip = self.PixelSnappedRect(&ExpandedOutlineRect(
                &source_box,
                outer_outset_x,
                outer_outset_y,
            ));
            let inner_clip = self.PixelSnappedRect(&ExpandedOutlineRect(
                &source_box,
                horizontal_offset,
                vertical_offset,
            ));
            let outer_clip_radii = ExpandCornerRadiiAxes(
                snapped_border_radii,
                outer_outset_x,
                outer_outset_y,
                Size {
                    width: outer_clip.width,
                    height: outer_clip.height,
                },
            );
            let inner_clip_radii = ExpandCornerRadiiAxes(
                snapped_border_radii,
                horizontal_offset,
                vertical_offset,
                Size {
                    width: inner_clip.width,
                    height: inner_clip.height,
                },
            );
            outline.dash_fit_thickness = outline_width;
            outline.stroke_width = outline_width * 2.2;
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kClipRoundedRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: outer_clip,
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &outer_clip_radii,
                    ),
                    corner_radii: outer_clip_radii,
                    ..Default::default()
                },
                self.node,
            );
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kClipOutRoundedRect,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect: inner_clip,
                    corner_radius: crate::contoured_border_geometry::UniformCornerRadius(
                        &inner_clip_radii,
                    ),
                    corner_radii: inner_clip_radii,
                    ..Default::default()
                },
                self.node,
            );
            for side_path in RoundedBorderSideClips(&outer_clip, &inner_clip, &inner_clip_radii) {
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSave,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kClipPath,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        path: side_path,
                        antialias: false,
                        ..Default::default()
                    },
                    self.node,
                );
                self.context.borrow_mut().Append(outline.clone(), self.node);
                self.context.borrow_mut().Append(
                    DisplayItem {
                        r#type: DisplayItemType::kRestore,
                        phase,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    self.node,
                );
            }
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
            return;
        }
        self.context.borrow_mut().Append(outline, self.node);
    }
}

fn ClampImageMapCoordinate(value: f64) -> f64 {
    LayoutUnit::from_f64(value).ToFloat() as f64
}

fn RectPath(left: f64, top: f64, right: f64, bottom: f64) -> Vec<PaintPathCommand> {
    if right <= left || bottom <= top {
        return Vec::new();
    }
    vec![
        PaintPathCommand {
            verb: PaintPathVerb::kMoveTo,
            point: Offset { x: left, y: top },
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kLineTo,
            point: Offset { x: right, y: top },
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kLineTo,
            point: Offset {
                x: right,
                y: bottom,
            },
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kLineTo,
            point: Offset { x: left, y: bottom },
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kClose,
            ..Default::default()
        },
    ]
}

fn EllipsePath(center_x: f64, center_y: f64, radius: f64) -> Vec<PaintPathCommand> {
    if radius <= 0.0 {
        return Vec::new();
    }
    const QUARTER_CIRCLE_WEIGHT: f64 = 0.7071067811865475244;
    vec![
        PaintPathCommand {
            verb: PaintPathVerb::kMoveTo,
            point: Offset {
                x: center_x + radius,
                y: center_y,
            },
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kConicTo,
            control1: Offset {
                x: center_x + radius,
                y: center_y + radius,
            },
            point: Offset {
                x: center_x,
                y: center_y + radius,
            },
            conic_weight: QUARTER_CIRCLE_WEIGHT,
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kConicTo,
            control1: Offset {
                x: center_x - radius,
                y: center_y + radius,
            },
            point: Offset {
                x: center_x - radius,
                y: center_y,
            },
            conic_weight: QUARTER_CIRCLE_WEIGHT,
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kConicTo,
            control1: Offset {
                x: center_x - radius,
                y: center_y - radius,
            },
            point: Offset {
                x: center_x,
                y: center_y - radius,
            },
            conic_weight: QUARTER_CIRCLE_WEIGHT,
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kConicTo,
            control1: Offset {
                x: center_x + radius,
                y: center_y - radius,
            },
            point: Offset {
                x: center_x + radius,
                y: center_y,
            },
            conic_weight: QUARTER_CIRCLE_WEIGHT,
            ..Default::default()
        },
        PaintPathCommand {
            verb: PaintPathVerb::kClose,
            ..Default::default()
        },
    ]
}

fn ImageMapAreaPath(
    area: &FocusedImageMapArea,
    border_box: PaintRect,
    image_effective_zoom: f64,
) -> Vec<PaintPathCommand> {
    if area.shape == ImageMapAreaShape::kDefault {
        return RectPath(
            border_box.x,
            border_box.y,
            border_box.x + border_box.width,
            border_box.y + border_box.height,
        );
    }
    let resolve = |value: f64, horizontal: bool| {
        ClampImageMapCoordinate(value) * image_effective_zoom
            + if horizontal {
                border_box.x
            } else {
                border_box.y
            }
    };
    match area.shape {
        ImageMapAreaShape::kRect if area.coordinates.len() >= 4 => RectPath(
            resolve(area.coordinates[0], true),
            resolve(area.coordinates[1], false),
            resolve(area.coordinates[2], true),
            resolve(area.coordinates[3], false),
        ),
        ImageMapAreaShape::kCircle if area.coordinates.len() >= 3 && area.coordinates[2] > 0.0 => {
            EllipsePath(
                resolve(area.coordinates[0], true),
                resolve(area.coordinates[1], false),
                ClampImageMapCoordinate(area.coordinates[2]) * image_effective_zoom,
            )
        }
        ImageMapAreaShape::kPoly if area.coordinates.len() >= 6 => {
            let point_count = area.coordinates.len() / 2;
            let mut path = Vec::with_capacity(point_count + 2);
            path.push(PaintPathCommand {
                verb: PaintPathVerb::kMoveTo,
                point: Offset {
                    x: resolve(area.coordinates[0], true),
                    y: resolve(area.coordinates[1], false),
                },
                ..Default::default()
            });
            for point in 1..point_count {
                path.push(PaintPathCommand {
                    verb: PaintPathVerb::kLineTo,
                    point: Offset {
                        x: resolve(area.coordinates[point * 2], true),
                        y: resolve(area.coordinates[point * 2 + 1], false),
                    },
                    ..Default::default()
                });
            }
            path.push(PaintPathCommand {
                verb: PaintPathVerb::kClose,
                ..Default::default()
            });
            path
        }
        _ => Vec::new(),
    }
}

fn FocusRingStrokeWidth(effective_zoom: f32) -> f64 {
    const WIDTH: f32 = 3.0;
    if effective_zoom >= 1.0 {
        (WIDTH * effective_zoom).floor().max(1.0) as f64
    } else {
        WIDTH as f64
    }
}

fn FragmentVisualRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> PaintRect {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    // core/paint/text_fragment_painter.cc:422-431. Layout owns the parent SVG
    // visual bound, already including glyph transforms, stroke and shadow.
    let mut paint_offset = FragmentPaintOffset(node, fragment_data);
    if let Some(svg) = fragment.SvgTextPaint() {
        return FragmentEnclosingRect(node, fragment_data, PaintRect {
            x: paint_offset.x + svg.visual_rect.offset.x,
            y: paint_offset.y + svg.visual_rect.offset.y,
            width: svg.visual_rect.size.width,
            height: svg.visual_rect.size.height,
        });
    }
    // text_fragment_painter.cc:98-99 shares this physical-line snap with the
    // text origin; moving the glyphs must move their visual rect as well.
    paint_offset.y += node
        .SourceCursor()
        .and_then(|cursor| cursor.TextLineSnapDelta())
        .unwrap_or(0.0);
    if let Some(rect) = fragment.ViewSelfInkOverflow() {
        return FragmentEnclosingRect(node, fragment_data, PaintRect {
            x: paint_offset.x + rect.offset.x,
            y: paint_offset.y + rect.offset.y,
            width: rect.size.width,
            height: rect.size.height,
        });
    }
    // Without FragmentItem ink overflow, unite the resident item's shaped
    // glyph ink (ResidentBoxGeometry::ViewTextGlyphInk).
    let mut rect = PaintRect {
        x: paint_offset.x,
        y: paint_offset.y,
        width: fragment.ViewSize().width,
        height: fragment.ViewSize().height,
    };
    if let Some(glyph) = fragment.ViewTextGlyphInk() {
        rect.union(PaintRect {
            x: paint_offset.x + glyph.offset.x,
            y: paint_offset.y + glyph.offset.y,
            width: glyph.size.width,
            height: glyph.size.height,
        });
    }
    let source = rect;
    for shadow in StyleTextShadows(FragmentStyle(fragment)) {
        // shadow_data.cc:32-42, shadow_list.cc:39-47. Include negative spread;
        // quantize blur extent before adding offsets and fragment coordinates.
        if shadow.inset {
            continue;
        }
        let extent = (1.5 * shadow.blur_radius).ceil() + shadow.spread;
        rect.union(PaintRect {
            x: source.x + shadow.offset.x - extent,
            y: source.y + shadow.offset.y - extent,
            width: source.width + 2.0 * extent,
            height: source.height + 2.0 * extent,
        });
    }
    FragmentEnclosingRect(node, fragment_data, rect)
}

fn UsesCompositedFixedBackground(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> bool {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    // PrePaint built the fixed-background properties (the BackgroundClip slot)
    // only for a box that can composite them; test those facts before the
    // live style reads.
    let has_background_clip = match fragment_data {
        Some(data) => data
            .PaintProperties()
            .is_some_and(|properties| properties.BackgroundClip().is_some()),
        None => node.fixed_background_properties().is_some(),
    };
    if node.fixed_background_acts_as_scroll() || !has_background_clip {
        return false;
    }
    if !fragment.paint.CanCompositeBackgroundAttachmentFixed()
        || fragment.paint.BackgroundTransfersToView()
        || !fragment.paint.BackgroundPaintLocation().PaintsBorderBox()
    {
        return false;
    }
    // BoxPainterBase over `style.BackgroundLayers()`: one fixed image layer.
    let Some(style) = fragment.Style() else {
        return false;
    };
    let background_images = style_values::Backgrounds(style);
    background_images.len() == 1
        && background_images[0].attachment == BackgroundAttachment::kFixed
        && (background_images[0].shader.is_some() || background_images[0].resource_id != 0)
}

// Source: box_fragment_painter.cc passes ToPixelSnappedRect(paint_rect) to
// ObjectPainter::RecordHitTestData and tracked-element metadata. This is the
// border box, not the enclosing visual-overflow rect used by DrawingRecorder.
fn PixelSnappedBorderBoxRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    size: Size,
) -> PaintRect {
    let paint_offset = FragmentPaintOffset(node, fragment_data);
    FragmentPixelSnappedRect(node, fragment_data, &PaintRect {
        x: paint_offset.x,
        y: paint_offset.y,
        width: size.width,
        height: size.height,
    })
}

/// A canvas background with both fixed and scrolling layers spans more than
/// one transform state, so its blend group cannot live inside either layer's
/// PaintRecord.  Give the group a retained Effect node and let LayerTile bind
/// its matching flat save-layer scope across all participating chunks.
fn CanvasBackgroundEffect(
    id: u64,
    local_state: &PropertyTreeState,
    output_clip: Arc<ClipPaintPropertyNode>,
    parent: Arc<EffectPaintPropertyNode>,
    blend_mode: PaintBlendMode,
    isolates_blending: bool,
) -> EffectPaintPropertyNode {
    EffectPaintPropertyNode::new(PaintPropertyNodeLifecycle::default(), id, paint_artifact::paint_property_tree::EffectPaintPropertyNodeState {
        compositor: Default::default(),
        backdrop_filter_bounds: None,
        self_or_ancestor_participates_in_view_transition: false,
        parent: Some(parent),
        local_transform_space: local_state.transform.clone(),
        output_clip: Some(output_clip),
        filter_reference_box: None,
        filter_viewport: None,
        filter_space_origin: Offset::default(),
        filter_reference_scale: 1.0,
        opacity: 1.0,
        blend_mode,
        filters: Default::default(),
        backdrop_filters: Default::default(),
        backdrop_filter_has_reference: false,
        backdrop_filter_clip: None,
        isolates_blending,
        has_mask: false,
        is_mask: false,
        direct_compositing_reasons: Default::default(),
    })
    .with_filter_presence()
    .with_inherited_view_transition()
}

fn CanvasBackgroundDisplayItemId(
    node: PaintObject<'_, '_>,
    item_type: DisplayItemIdType,
    layer_ordinal: usize,
) -> DisplayItemId {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    CanvasBackgroundDisplayItemIdForClient(
        node,
        fragment.paint.DisplayItemClientId(),
        item_type,
        layer_ordinal,
    )
}

/// CanvasBackgroundDisplayItemId recorded under `client_id`, the LayoutView's
/// own client or its scrolling background client
/// (ViewContentsBackgroundClient).
fn CanvasBackgroundDisplayItemIdForClient(
    node: PaintObject<'_, '_>,
    client_id: u64,
    item_type: DisplayItemIdType,
    layer_ordinal: usize,
) -> DisplayItemId {
    // LayoutView never fragments. Use ScopedDisplayItemFragment's occurrence
    // field to give each independently transformed canvas layer a stable
    // semantic record identity while retaining the source LayoutView client.
    let occurrence = u32::try_from(layer_ordinal).expect("canvas layer count must fit u32");
    DisplayItemId {
        client_id,
        r#type: item_type,
        fragment: node
            .DisplayItemFragment()
            .checked_add(occurrence)
            .expect("canvas display item fragment must fit u32"),
    }
}

/// The LayoutView canvas background, read live from the resident root and
/// body fragments (PaintFragmentCursor::CanvasBackground; ViewPainter,
/// view_painter.cc:76-449). Its style is the selected element's live
/// ComputedStyle. A hand-built fixture without a source cursor has none.
fn CanvasBackground<'n>(node: PaintObject<'n, '_>) -> Option<CanvasBackgroundPaintView<'n>> {
    node.SourceCursor()?.CanvasBackground()
}

#[allow(dead_code)]
fn CanvasBackgroundRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    scrolling: bool,
) -> Option<PaintRect> {
    node.Fragment()?;
    CanvasBackground(node)?;
    ViewBackgroundRect(node, fragment_data, scrolling)
}

/// The Layout fragment cursor whose fragment is DOM node `node_id`.
fn FindCursorByNodeId(
    cursor: layout::result::PaintFragmentCursor<'_>,
    node_id: u64,
) -> Option<layout::result::PaintFragmentCursor<'_>> {
    if node_id == 0 {
        return None;
    }
    if cursor
        .PaintDataOption()
        .is_some_and(|fragment| fragment.ViewNodeId() == node_id)
    {
        return Some(cursor);
    }
    cursor
        .Children()
        .find_map(|child| FindCursorByNodeId(child, node_id))
}

/// ViewPainter uses the document element's LocalBorderBoxProperties but
/// replaces its CSS transform with PreTransform. This preserves paint-offset
/// and sticky translations as well as the element's clip/effect state.
#[allow(dead_code)]
fn CanvasBackgroundPaintState(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> PropertyTreeState {
    match node.Fragment().and_then(|_| CanvasBackground(node)) {
        Some(canvas) => CanvasBackgroundPaintStateFor(node, fragment_data, &canvas),
        None => FragmentContentsProperties(node, fragment_data),
    }
}

/// CanvasBackgroundPaintState for a canvas selection the caller already read.
fn CanvasBackgroundPaintStateFor(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    canvas: &CanvasBackgroundPaintView<'_>,
) -> PropertyTreeState {
    let document_element_node_id = canvas.document_element_node_id;
    // Source: view_painter.cc:166-188 uses document.documentElement()'s
    // LayoutObject, which is always a descendant of the LayoutView. The
    // LayoutView fragment carries the same DOM input identity (its node is the
    // document), so search below it; matching the LayoutView itself would
    // substitute its border-box (non-scrolling) state for the root element's.
    // The lookup walks Layout's fragment cursor directly: it only needs the
    // element's FragmentData, as Chromium reads documentElement's
    // LayoutObject without traversing paint objects.
    let Some(document_element) = node.SourceCursor().and_then(|cursor| {
        cursor
            .Children()
            .find_map(|child| FindCursorByNodeId(child, document_element_node_id))
    }) else {
        return FragmentContentsProperties(node, fragment_data);
    };
    // view_painter.cc:181-188: the document element's
    // FirstFragment().LocalBorderBoxProperties() with PreTransform()
    // (fragment_data.cc:55-65) as its transform.
    match document_element.PrePaintData::<PrePaintFragmentData>() {
        Some(data) => {
            let mut state = data.LocalBorderBoxProperties();
            state.transform =
                paint_artifact::property_cell::with_access(|access| data.PreTransform(access));
            state
        }
        // Only a hand-built fixture has no PrePaint FragmentData.
        None => FragmentContentsProperties(node, fragment_data),
    }
}

#[allow(dead_code)]
fn CanvasBackgroundRectInState(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    scrolling: bool,
    destination: &PropertyTreeState,
) -> Option<PaintRect> {
    ViewBackgroundRectInState(
        node,
        fragment_data,
        CanvasBackgroundRect(node, fragment_data, scrolling),
        destination,
    )
}

/// A ViewBackgroundRect (LayoutView contents space) mapped into
/// `destination`'s transform space.
fn ViewBackgroundRectInState(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    rect: Option<PaintRect>,
    destination: &PropertyTreeState,
) -> Option<PaintRect> {
    let rect = rect?;
    SourceToDestinationRect(
        &FragmentContentsTransform(node, fragment_data),
        &destination.transform,
        rect,
    )
}

/// ViewPainter's BoxBackgroundPaintContext uses the document element's
/// stitched border box for image sizing and positioning even though the draw
/// destination is the LayoutView canvas. The exported paint offset is already
/// in LayoutView contents space, matching the ordinary (unmapped) source path.
#[allow(dead_code)]
fn CanvasBackgroundPositioningBoxRect(
    node: PaintObject<'_, '_>,
    box_type: BackgroundBox,
) -> PaintRect {
    node.Fragment()
        .expect("canvas background requires a fragment");
    let canvas = CanvasBackground(node)
        .expect("canvas background positioning requires document-element geometry");
    CanvasBackgroundPositioningBoxRectFor(&canvas, box_type)
}

fn CanvasBackgroundPositioningBoxRectFor(
    canvas: &CanvasBackgroundPaintView<'_>,
    box_type: BackgroundBox,
) -> PaintRect {
    let mut rect = PaintRect {
        x: canvas.document_element_paint_offset.x,
        y: canvas.document_element_paint_offset.y,
        width: canvas.document_element_size.width,
        height: canvas.document_element_size.height,
    };
    let box_type = UsedBackgroundGeometryBox(box_type);
    if box_type == BackgroundBox::kBorderBox {
        return rect;
    }
    rect = ContractPaintRect(rect, canvas.document_element_border);
    if box_type == BackgroundBox::kPaddingBox {
        return rect;
    }
    ContractPaintRect(rect, canvas.document_element_padding)
}

/// With a remapped document-element paint state the root paint offset is
/// already encoded by the property tree. Chromium therefore uses the mapped
/// canvas origin as BackgroundImageGeometry's offset instead of subtracting
/// the document element's LayoutView-space paint offset.
#[allow(dead_code)]
fn CanvasBackgroundPositioningBoxRectInState(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    box_type: BackgroundBox,
    destination: &PropertyTreeState,
    mapped_canvas_rect: PaintRect,
) -> PaintRect {
    node.Fragment()
        .expect("canvas background requires a fragment");
    let canvas = CanvasBackground(node)
        .expect("canvas background positioning requires document-element geometry");
    CanvasBackgroundPositioningBoxRectInStateFor(
        node,
        fragment_data,
        &canvas,
        box_type,
        destination,
        mapped_canvas_rect,
    )
}

fn CanvasBackgroundPositioningBoxRectInStateFor(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    canvas: &CanvasBackgroundPaintView<'_>,
    box_type: BackgroundBox,
    destination: &PropertyTreeState,
    mapped_canvas_rect: PaintRect,
) -> PaintRect {
    if FragmentContentsTransform(node, fragment_data)
        .lifecycle
        .same_node(&destination.transform.lifecycle)
    {
        return CanvasBackgroundPositioningBoxRectFor(canvas, box_type);
    }
    let mut rect = PaintRect {
        x: mapped_canvas_rect.x,
        y: mapped_canvas_rect.y,
        width: canvas.document_element_size.width,
        height: canvas.document_element_size.height,
    };
    let box_type = UsedBackgroundGeometryBox(box_type);
    if box_type == BackgroundBox::kBorderBox {
        return rect;
    }
    rect = ContractPaintRect(rect, canvas.document_element_border);
    if box_type == BackgroundBox::kPaddingBox {
        return rect;
    }
    ContractPaintRect(rect, canvas.document_element_padding)
}

fn ViewBackgroundRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    scrolling: bool,
) -> Option<PaintRect> {
    let fragment = node.Fragment()?;
    let paint_offset = FragmentPaintOffset(node, fragment_data);
    let source_background = fragment.paint.ViewBackgroundRect().map(|rect| PaintRect {
        x: paint_offset.x + rect.offset.x,
        y: paint_offset.y + rect.offset.y,
        width: rect.size.width,
        height: rect.size.height,
    });
    if !scrolling {
        return Some(
            FragmentPixelSnappedRect(node, fragment_data, &source_background.unwrap_or(PaintRect {
                x: paint_offset.x,
                y: paint_offset.y,
                width: fragment.ViewSize().width,
                height: fragment.ViewSize().height,
            })),
        );
    }
    let viewport = node.DocumentResources().map(|resources| &**resources)
        .and_then(|resources| {
            resources.viewport.map(|viewport| {
                let zoom = resources.layout_zoom_factor.max(f64::MIN_POSITIVE);
                Size {
                    width: viewport.size.width as f64 * zoom,
                    height: viewport.size.height as f64 * zoom,
                }
            })
        })
        .unwrap_or(fragment.ViewSize());
    // One live LayoutBox::ScrollWidth/ScrollHeight read (LayoutView::
    // DocumentRect, view_painter.cc:126-135) serves both axes.
    let scroll_size = fragment.ViewScrollSize();
    let mut rect = PaintRect {
        x: paint_offset.x,
        y: paint_offset.y,
        width: viewport
            .width
            .max(fragment.ViewSize().width)
            .max(scroll_size.width),
        height: viewport
            .height
            .max(fragment.ViewSize().height)
            .max(scroll_size.height),
    };
    if let Some(source_background) = source_background {
        rect.union(source_background);
    }
    Some(FragmentPixelSnappedRect(node, fragment_data, &rect))
}

fn ExpandedOutlineRect(
    rect: &PaintRect,
    horizontal_outset: f64,
    vertical_outset: f64,
) -> PaintRect {
    PaintRect {
        x: rect.x - horizontal_outset,
        y: rect.y - vertical_outset,
        width: rect.width + 2.0 * horizontal_outset,
        height: rect.height + 2.0 * vertical_outset,
    }
}

fn UnionRects(rects: &[PaintRect]) -> PaintRect {
    let mut result = rects[0];
    for rect in rects.iter().skip(1) {
        let left = result.x.min(rect.x);
        let top = result.y.min(rect.y);
        let right = (result.x + result.width).max(rect.x + rect.width);
        let bottom = (result.y + result.height).max(rect.y + rect.height);
        result = PaintRect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        };
    }
    result
}

#[derive(Clone, Copy, Debug)]
struct BoundaryPoint(f64, f64);

impl PartialEq for BoundaryPoint {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for BoundaryPoint {}
impl PartialOrd for BoundaryPoint {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for BoundaryPoint {
    fn cmp(&self, other: &Self) -> Ordering {
        fn compare(left: f64, right: f64) -> Ordering {
            if left == right {
                Ordering::Equal
            } else {
                left.total_cmp(&right)
            }
        }
        compare(self.0, other.0).then_with(|| compare(self.1, other.1))
    }
}

fn AppendUnionBoundary(input: &[PaintRect], path: &mut Vec<PaintPathCommand>) {
    let mut rects = Vec::new();
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    for rect in input {
        if rect.width <= 0.0 || rect.height <= 0.0 {
            continue;
        }
        rects.push(*rect);
        xs.push(rect.x);
        xs.push(rect.x + rect.width);
        ys.push(rect.y);
        ys.push(rect.y + rect.height);
    }
    if rects.is_empty() {
        return;
    }
    xs.stable_sort_by(f64::total_cmp);
    xs.dedup_by(|left, right| *left == *right);
    ys.stable_sort_by(f64::total_cmp);
    ys.dedup_by(|left, right| *left == *right);
    let columns = xs.len() - 1;
    let rows = ys.len() - 1;
    let mut covered = vec![false; columns * rows];
    let cell = |x: usize, y: usize| y * columns + x;
    for y in 0..rows {
        let middle_y = (ys[y] + ys[y + 1]) / 2.0;
        for x in 0..columns {
            let middle_x = (xs[x] + xs[x + 1]) / 2.0;
            covered[cell(x, y)] = rects.iter().any(|rect| {
                middle_x >= rect.x
                    && middle_x < rect.x + rect.width
                    && middle_y >= rect.y
                    && middle_y < rect.y + rect.height
            });
        }
    }

    let mut edges: BTreeMap<BoundaryPoint, Vec<BoundaryPoint>> = BTreeMap::new();
    let mut add_edge = |start: BoundaryPoint, end: BoundaryPoint| {
        edges.entry(start).or_default().push(end);
    };
    for y in 0..rows {
        for x in 0..columns {
            if !covered[cell(x, y)] {
                continue;
            }
            if y == 0 || !covered[cell(x, y - 1)] {
                add_edge(BoundaryPoint(xs[x], ys[y]), BoundaryPoint(xs[x + 1], ys[y]));
            }
            if x + 1 == columns || !covered[cell(x + 1, y)] {
                add_edge(
                    BoundaryPoint(xs[x + 1], ys[y]),
                    BoundaryPoint(xs[x + 1], ys[y + 1]),
                );
            }
            if y + 1 == rows || !covered[cell(x, y + 1)] {
                add_edge(
                    BoundaryPoint(xs[x + 1], ys[y + 1]),
                    BoundaryPoint(xs[x], ys[y + 1]),
                );
            }
            if x == 0 || !covered[cell(x - 1, y)] {
                add_edge(BoundaryPoint(xs[x], ys[y + 1]), BoundaryPoint(xs[x], ys[y]));
            }
        }
    }

    let mut remaining = 0;
    for destinations in edges.values() {
        remaining += destinations.len();
    }
    while remaining != 0 {
        let start = *edges.first_key_value().unwrap().0;
        let mut current = start;
        let mut previous: Option<BoundaryPoint> = None;
        path.push(PaintPathCommand {
            verb: PaintPathVerb::kMoveTo,
            point: Offset {
                x: current.0,
                y: current.1,
            },
            ..Default::default()
        });
        let max_steps = remaining + 1;
        for _guard in 0..max_steps {
            let Some(destinations) = edges.get(&current) else {
                panic!("outline union produced an open boundary");
            };
            if destinations.is_empty() {
                panic!("outline union produced an open boundary");
            }
            let mut selected = destinations.len() - 1;
            if let Some(previous) = previous {
                if destinations.len() > 1 {
                    let direction = |from: BoundaryPoint, to: BoundaryPoint| {
                        if to.0 > from.0 {
                            0
                        } else if to.1 > from.1 {
                            1
                        } else if to.0 < from.0 {
                            2
                        } else {
                            3
                        }
                    };
                    let incoming = direction(previous, current);
                    let mut best_score = 4;
                    for (candidate, &destination) in destinations.iter().enumerate() {
                        let turn = (direction(current, destination) - incoming + 4) % 4;
                        let score = if turn == 1 {
                            0
                        } else if turn == 0 {
                            1
                        } else if turn == 3 {
                            2
                        } else {
                            3
                        };
                        if score < best_score {
                            best_score = score;
                            selected = candidate;
                        }
                    }
                }
            }
            let (next, empty) = {
                let destinations = edges.get_mut(&current).unwrap();
                let next = destinations.remove(selected);
                (next, destinations.is_empty())
            };
            if empty {
                edges.remove(&current);
            }
            remaining -= 1;
            path.push(PaintPathCommand {
                verb: PaintPathVerb::kLineTo,
                point: Offset {
                    x: next.0,
                    y: next.1,
                },
                ..Default::default()
            });
            previous = Some(current);
            current = next;
            if current == start {
                path.push(PaintPathCommand {
                    verb: PaintPathVerb::kClose,
                    ..Default::default()
                });
                break;
            }
        }
    }
}

fn IsSpecialBackgroundClip(box_type: BackgroundBox) -> bool {
    matches!(
        box_type,
        BackgroundBox::kText | BackgroundBox::kBorderArea | BackgroundBox::kBorderAreaText
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct BackgroundDestinationRects {
    unsnapped: PaintRect,
    snapped: PaintRect,
}

fn ContractPaintRect(mut rect: PaintRect, edges: Edges) -> PaintRect {
    rect.x += edges.left;
    rect.y += edges.top;
    rect.width = (rect.width - edges.left - edges.right).max(0.0);
    rect.height = (rect.height - edges.top - edges.bottom).max(0.0);
    rect
}

fn IntersectPaintRects(a: PaintRect, b: PaintRect) -> PaintRect {
    let left = a.x.max(b.x);
    let top = a.y.max(b.y);
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    PaintRect {
        x: left,
        y: top,
        width: (right - left).max(0.0),
        height: (bottom - top).max(0.0),
    }
}

fn BorderEdgeObscuresBackground(
    present: bool,
    width: f64,
    color: Color,
    mut style: BorderLineStyle,
) -> bool {
    // BorderEdge::EffectiveStyle collapses narrow multi-line borders to solid
    // before ObscuresBackground() examines the style.
    if (style == BorderLineStyle::kDouble && width < 3.0)
        || (matches!(style, BorderLineStyle::kGroove | BorderLineStyle::kRidge) && width <= 1.0)
    {
        style = BorderLineStyle::kSolid;
    }
    present
        && color.alpha >= 1.0
        && !matches!(
            style,
            BorderLineStyle::kHidden
                | BorderLineStyle::kDotted
                | BorderLineStyle::kDashed
                | BorderLineStyle::kDouble
        )
}

// Chromium: background_image_geometry.cc:209-280 and
// box_background_paint_context.cc:248-297.  Keep both rectangles: source
// positioning uses the unsnapped intent while raster work uses border-aligned
// snapped bounds.
fn ResolveBackgroundDestinationRects(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    layer: &BackgroundImageLayer,
    phase: PaintPhase,
    attachment: BackgroundAttachment,
    paint_rect: PaintRect,
    has_geometry_override: bool,
) -> BackgroundDestinationRects {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let paint = &fragment.paint;
    let mut result = BackgroundDestinationRects {
        unsnapped: paint_rect,
        snapped: FragmentPixelSnappedRect(node, fragment_data, &paint_rect),
    };

    // Fixed backgrounds use the viewport destination directly.  Border-derived
    // contraction is also unsafe outside an ordinary self-background pass and
    // for the same exceptional box geometries rejected by Blink's context.
    let disallow_border_derived_adjustment = attachment == BackgroundAttachment::kFixed
        || has_geometry_override
        || !paint_artifact::paint_phase::ShouldPaintSelfBlockBackground(phase)
        || paint.Display() == Display::kTableCell
        || fragment.IsPageContainer()
        || fragment.IsPageBorderBox()
        || fragment.StitchedDecoration().is_some()
        || node.paint_layer_is_fragmented()
        || FragmentStyle(fragment).HasBorderShape()
        || !FragmentStyle(fragment).BorderImage().GetImage().is_null()
        || fragment.ViewHasCollapsedBorders();

    if layer.clip == BackgroundBox::kNoClip
        || UsedBackgroundGeometryBox(layer.clip) != BackgroundBox::kBorderBox
        || disallow_border_derived_adjustment
    {
        return result;
    }

    let border = IncludedBorderEdges(fragment);
    let inner = ContractPaintRect(paint_rect, border);
    let snapped_inner = FragmentPixelSnappedRect(node, fragment_data, &inner);
    let sides = &fragment.BorderSides();
    // BorderEdge colors from ComputedStyle::GetBorderEdgeInfo (VisitedDependentColor).
    let colors = crate::fragment_style::StyleBorderColors(FragmentStyle(fragment));
    let obscures = [
        BorderEdgeObscuresBackground(sides.top, border.top, colors[0], paint.BorderStyles()[0]),
        BorderEdgeObscuresBackground(sides.right, border.right, colors[1], paint.BorderStyles()[1]),
        BorderEdgeObscuresBackground(
            sides.bottom,
            border.bottom,
            colors[2],
            paint.BorderStyles()[2],
        ),
        BorderEdgeObscuresBackground(sides.left, border.left, colors[3], paint.BorderStyles()[3]),
    ];

    if obscures[0] {
        let bottom = result.unsnapped.y + result.unsnapped.height;
        result.unsnapped.y += border.top;
        result.unsnapped.height = (bottom - result.unsnapped.y).max(0.0);
        let bottom = result.snapped.y + result.snapped.height;
        result.snapped.y = snapped_inner.y;
        result.snapped.height = (bottom - result.snapped.y).max(0.0);
    }
    if obscures[1] {
        result.unsnapped.width = (result.unsnapped.width - border.right).max(0.0);
        result.snapped.width = (snapped_inner.x + snapped_inner.width - result.snapped.x).max(0.0);
    }
    if obscures[2] {
        result.unsnapped.height = (result.unsnapped.height - border.bottom).max(0.0);
        result.snapped.height =
            (snapped_inner.y + snapped_inner.height - result.snapped.y).max(0.0);
    }
    if obscures[3] {
        let right = result.unsnapped.x + result.unsnapped.width;
        result.unsnapped.x += border.left;
        result.unsnapped.width = (right - result.unsnapped.x).max(0.0);
        let right = result.snapped.x + result.snapped.width;
        result.snapped.x = snapped_inner.x;
        result.snapped.width = (right - result.snapped.x).max(0.0);
    }
    result
}

// Source: box_painter_base.cc:849-850 (DrawTiledBackground):
// `tiling_info.phase = snapped_dest.offset + geometry.ComputePhase()`, and
// box_painter_base.cc:799 "The phase is never snapped." BackgroundImageGeometry
// keeps the tile's offset within the unsnapped dest rect unsnapped
// (background_image_geometry.cc:179-193 SetRepeatX/Y, and :125-134 for a
// non-positive no-repeat offset); only a positive no-repeat offset moves the
// dest rect and rounds its origin (background_image_geometry.cc:111-124), with
// a zero phase. So a centred 1600px image in a 1265px box keeps its -167.5px
// offset and is sampled between texels, as Chromium draws it.
fn TiledBitmapPhaseTile(
    tile: PaintRect,
    snapped_tile: PaintRect,
    unsnapped_destination: PaintRect,
    snapped_destination: PaintRect,
    repeat_x: bool,
    repeat_y: bool,
) -> PaintRect {
    let axis = |repeat: bool, tile_origin: f64, unsnapped: f64, snapped: f64, rounded: f64| {
        let offset = tile_origin - unsnapped;
        if !repeat && offset > 0.0 {
            rounded
        } else {
            snapped + offset
        }
    };
    PaintRect {
        x: axis(
            repeat_x,
            tile.x,
            unsnapped_destination.x,
            snapped_destination.x,
            snapped_tile.x,
        ),
        y: axis(
            repeat_y,
            tile.y,
            unsnapped_destination.y,
            snapped_destination.y,
            snapped_tile.y,
        ),
        ..snapped_tile
    }
}

fn ConstrainBackgroundDestinationToTile(
    mut destination: PaintRect,
    tile: PaintRect,
    repeat_x: bool,
    repeat_y: bool,
) -> PaintRect {
    if !repeat_x {
        let clipped = IntersectPaintRects(
            PaintRect {
                y: destination.y,
                height: destination.height,
                ..tile
            },
            destination,
        );
        destination.x = clipped.x;
        destination.width = clipped.width;
    }
    if !repeat_y {
        let clipped = IntersectPaintRects(
            PaintRect {
                x: destination.x,
                width: destination.width,
                ..tile
            },
            destination,
        );
        destination.y = clipped.y;
        destination.height = clipped.height;
    }
    destination
}

fn CropBackgroundSourceRect(
    source: PaintRect,
    full_destination: PaintRect,
    destination: PaintRect,
    unsnapped_destination: PaintRect,
    tile_size: Size,
) -> PaintRect {
    if tile_size.width <= 0.0 || tile_size.height <= 0.0 {
        return PaintRect::default();
    }
    let scale_x = source.width / tile_size.width;
    let scale_y = source.height / tile_size.height;
    PaintRect {
        x: source.x + (destination.x - full_destination.x) * scale_x,
        y: source.y + (destination.y - full_destination.y) * scale_y,
        width: unsnapped_destination.width * scale_x,
        height: unsnapped_destination.height * scale_y,
    }
}

fn BackgroundBoxRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    painters: &PainterRegistry,
    box_type: BackgroundBox,
) -> PaintRect {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let decoration = DecorationRect(node, fragment_data, painters);
    let x = decoration.x;
    let y = decoration.y;
    let box_type = UsedBackgroundGeometryBox(box_type);
    if box_type == BackgroundBox::kBorderBox {
        return decoration;
    }
    let border = IncludedBorderEdges(fragment);
    if box_type == BackgroundBox::kPaddingBox {
        return PaintRect {
            x: x + border.left,
            y: y + border.top,
            width: (decoration.width - border.left - border.right).max(0.0),
            height: (decoration.height - border.top - border.bottom).max(0.0),
        };
    }
    PaintRect {
        x: x + border.left + fragment.Padding().left,
        y: y + border.top + fragment.Padding().top,
        width: fragment.ViewContentSize().width,
        height: fragment.ViewContentSize().height,
    }
}

fn BackgroundBoxRectWithin(
    node: PaintObject<'_, '_>,
    box_type: BackgroundBox,
    mut rect: PaintRect,
) -> PaintRect {
    let box_type = UsedBackgroundGeometryBox(box_type);
    if box_type == BackgroundBox::kBorderBox {
        return rect;
    }
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let border = IncludedBorderEdges(fragment);
    rect.x += border.left;
    rect.y += border.top;
    rect.width = (rect.width - border.left - border.right).max(0.0);
    rect.height = (rect.height - border.top - border.bottom).max(0.0);
    if box_type == BackgroundBox::kPaddingBox {
        return rect;
    }
    rect.x += fragment.Padding().left;
    rect.y += fragment.Padding().top;
    rect.width = (rect.width - fragment.Padding().left - fragment.Padding().right).max(0.0);
    rect.height = (rect.height - fragment.Padding().top - fragment.Padding().bottom).max(0.0);
    rect
}

fn EffectiveBackgroundAttachment(
    node: PaintObject<'_, '_>,
    layer: &BackgroundImageLayer,
) -> BackgroundAttachment {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    match layer.attachment {
        BackgroundAttachment::kFixed
            if fragment.IsPageBorderBox()
                && !fragment
                    .PageDocumentBackgroundGeometry()
                    .is_some_and(|geometry| geometry.has_background_fixed_to_viewport) =>
        {
            BackgroundAttachment::kScroll
        }
        BackgroundAttachment::kFixed
            if fragment.IsPageContainer()
                && !fragment
                    .PageContainerBackgroundGeometry()
                    .is_some_and(|geometry| geometry.has_background_fixed_to_viewport) =>
        {
            BackgroundAttachment::kScroll
        }
        BackgroundAttachment::kFixed if node.fixed_background_acts_as_scroll() => {
            BackgroundAttachment::kScroll
        }
        // A local attachment only establishes scrolling geometry on an actual
        // source scroll owner. Without one, Chromium paints it in border-box
        // space and it is visually equivalent to scroll attachment.
        BackgroundAttachment::kLocal if !fragment.ViewHasScrollContainer() => {
            BackgroundAttachment::kScroll
        }
        attachment => attachment,
    }
}

fn FixedBackgroundPositioningArea(node: PaintObject<'_, '_>) -> Option<PaintRect> {
    let _fragment = node.Fragment()?;
    let resources = node.DocumentResources()?;
    let viewport = resources.viewport?;
    let zoom = resources.layout_zoom_factor.max(f64::MIN_POSITIVE);
    let size = paint_input_types::layout_input::Size {
        width: viewport.size.width as f64 * zoom,
        height: viewport.size.height as f64 * zoom,
    };
    // Source: box_background_paint_context.cc FixedAttachmentPositioningArea.
    // GeometryMapper::SourceToDestinationProjection maps the viewport origin
    // from the frame viewport's transform space into the painting chunk's
    // (the occurrence's LocalBorderBoxProperties transform, whose LOCAL
    // space the background records in). As in Chromium, the viewport size
    // remains in LayoutZoomFactor coordinates; the root transform
    // subsequently affects the fixed image.
    let local_transform = match node.FragmentData() {
        Some(data) => &data.LocalBorderBoxPropertiesRef()?.transform,
        None => &node.properties().transform,
    };
    let viewport_transform = node.FixedBackgroundViewportTransform()?;
    let projection = paint_artifact::geometry_mapper::SourceToDestinationProjection(
        &viewport_transform,
        local_transform,
    )?;
    let origin = MapRectWithTransforms(
        PaintRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        },
        std::slice::from_ref(&projection),
        false,
    )?;
    Some(PaintRect {
        x: origin.x,
        y: origin.y,
        width: size.width,
        height: size.height,
    })
}

fn ContentsBackgroundBorderRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    painters: &PainterRegistry,
) -> PaintRect {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let border = IncludedBorderEdges(fragment);
    let mut rect = BackgroundPositioningBoxRect(node, fragment_data, painters, BackgroundBox::kBorderBox);
    // LayoutBox::ScrollWidth/Height describe the scrolling padding area. The
    // background painter adds the border widths while recording the local
    // layer into scrolling-contents space.
    let scroll_size = fragment.ViewScrollSize();
    rect.width = scroll_size.width + border.left + border.right;
    rect.height = scroll_size.height + border.top + border.bottom;
    rect
}

fn ScrollingBackgroundVisualRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> PaintRect {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let local = fragment
        .ViewScrollContainer()
        .expect("scrolling background requires a scroll container")
        .scrolling_background_visual_rect;
    PaintRect {
        x: FragmentPaintOffset(node, fragment_data).x + local.offset.x,
        y: FragmentPaintOffset(node, fragment_data).y + local.offset.y,
        width: local.size.width,
        height: local.size.height,
    }
}

// cpp: paint/box_model_object_painter.cc:39-60
// cpp: paint/box_fragment_painter.cc:2177-2202
fn LocalBackgroundBorderRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    painters: &PainterRegistry,
) -> PaintRect {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let mut rect = ContentsBackgroundBorderRect(node, fragment_data, painters);
    // BoxModelObjectPainter::AdjustRectForScrolledContent and the fragment
    // equivalent both consume the source pixel-snapped scroll displacement.
    // Border-box painting has no ScrollTranslation property, so apply that
    // displacement explicitly to the enlarged local-background rectangle.
    rect.x -= fragment.ViewScrolledContentOffset().x;
    rect.y -= fragment.ViewScrolledContentOffset().y;
    rect
}

fn BackgroundPositioningBoxRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
    painters: &PainterRegistry,
    box_type: BackgroundBox,
) -> PaintRect {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let box_type = UsedBackgroundGeometryBox(box_type);
    if let Some(page) = fragment
        .IsPageContainer()
        .then(|| fragment.PageContainerBackgroundGeometry())
        .flatten()
    {
        let mut rect = PaintRect {
            x: page.root_element_paint_offset.x + page.positioning_box_offset.x,
            y: page.root_element_paint_offset.y + page.positioning_box_offset.y,
            width: page.positioning_size.width,
            height: page.positioning_size.height,
        };
        if box_type == BackgroundBox::kBorderBox {
            return rect;
        }
        rect = ContractPaintRect(rect, page.border);
        if box_type == BackgroundBox::kPaddingBox {
            return rect;
        }
        return ContractPaintRect(rect, page.padding);
    }
    if let Some(page) = fragment
        .IsPageBorderBox()
        .then(|| fragment.PageDocumentBackgroundGeometry())
        .flatten()
    {
        let mut rect = PaintRect {
            x: FragmentPaintOffset(node, fragment_data).x - page.positioning_area_offset.x,
            y: FragmentPaintOffset(node, fragment_data).y - page.positioning_area_offset.y,
            width: page.positioning_size.width,
            height: page.positioning_size.height,
        };
        if box_type == BackgroundBox::kBorderBox {
            return rect;
        }
        rect = ContractPaintRect(rect, page.border);
        if box_type == BackgroundBox::kPaddingBox {
            return rect;
        }
        return ContractPaintRect(rect, page.padding);
    }
    let stitched_data = fragment.StitchedDecoration();
    let Some(stitched) = stitched_data.as_ref() else {
        return BackgroundBoxRect(node, fragment_data, painters, box_type);
    };
    let mut rect = PaintRect {
        x: FragmentPaintOffset(node, fragment_data).x + stitched.fragment_origin.x - stitched.fragment_offset.x,
        y: FragmentPaintOffset(node, fragment_data).y + stitched.fragment_origin.y - stitched.fragment_offset.y,
        width: stitched.size.width,
        height: stitched.size.height,
    };
    if box_type == BackgroundBox::kBorderBox {
        return rect;
    }
    rect = PaintRect {
        x: rect.x + fragment.Borders().left,
        y: rect.y + fragment.Borders().top,
        width: (rect.width - fragment.Borders().left - fragment.Borders().right).max(0.0),
        height: (rect.height - fragment.Borders().top - fragment.Borders().bottom).max(0.0),
    };
    if box_type == BackgroundBox::kPaddingBox {
        return rect;
    }
    PaintRect {
        x: rect.x + fragment.Padding().left,
        y: rect.y + fragment.Padding().top,
        width: (rect.width - fragment.Padding().left - fragment.Padding().right).max(0.0),
        height: (rect.height - fragment.Padding().top - fragment.Padding().bottom).max(0.0),
    }
}

fn BackgroundRadiiForRect(
    node: PaintObject<'_, '_>,
    box_type: BackgroundBox,
    rect: PaintRect,
) -> PaintCornerRadii {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    if !StyleMayHaveCornerRadius(fragment) {
        return PaintCornerRadii::default();
    }
    let insets = BackgroundInsets(node, box_type);
    ResolveCornerRadiiForStyle(
        node.Style(),
        &fragment.BorderSides(),
        Size {
            width: rect.width + insets.left + insets.right,
            height: rect.height + insets.top + insets.bottom,
        },
        insets,
    )
}

fn BackgroundBleedInset(node: PaintObject<'_, '_>, painters: &PainterRegistry) -> Option<Edges> {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let style = FragmentStyle(fragment);
    if !BackgroundRadii(node, BackgroundBox::kBorderBox, painters).HasRadius()
        || fragment.paint.SourceKind() == NodeKind::kFieldset
    {
        return None;
    }
    let border = IncludedBorderEdges(fragment);
    let widths = [border.top, border.right, border.bottom, border.left];
    let mut fraction = 0.5;
    for (edge, width) in widths.into_iter().enumerate() {
        let border_style = fragment.paint.BorderStyles()[edge];
        if width <= 0.0
            || crate::fragment_style::StyleBorderColor(style, edge).alpha < 1.0
            || border_style == BorderLineStyle::kNone
            || border_style == BorderLineStyle::kDashed
            || border_style == BorderLineStyle::kDotted
        {
            return None;
        }
        if border_style == BorderLineStyle::kDouble {
            fraction = 1.0 / 6.0;
        }
    }
    Some(Edges {
        top: border.top * fraction,
        right: border.right * fraction,
        bottom: border.bottom * fraction,
        left: border.left * fraction,
    })
}

fn FindImage<'a>(node: PaintObject<'a, '_>, id: u64) -> &'a PaintImage {
    FindAvailableImage(node, id).unwrap_or_else(|| {
        panic!("paint image must exist with dimensions, scale and width*height RGBA bytes")
    })
}

fn FindAvailableReplacedImage<'a>(node: PaintObject<'a, '_>, id: u64) -> Option<&'a PaintImage> {
    FindAvailableImage(node, id)
}

fn FindAvailableImage<'a>(node: PaintObject<'a, '_>, id: u64) -> Option<&'a PaintImage> {
    let _fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let Some(resources) = node.DocumentResources() else {
        if browser_tracing::profile_input() {
            eprintln!("paint-image-profile id={id} resources=none");
        }
        return None;
    };
    let images = &resources.images;
    let Some(found) = images.iter().find(|image| image.id == id) else {
        if browser_tracing::profile_input() {
            eprintln!(
                "paint-image-profile id={id} missing catalog_len={} catalog_ids={:?}",
                images.len(),
                images.iter().map(|image| image.id).collect::<Vec<_>>()
            );
        }
        return None;
    };
    let available = IsPaintImageAvailable(found);
    if browser_tracing::profile_input() && !available {
        eprintln!(
            "paint-image-profile id={id} unavailable size={}x{} scale={} bitmap_bytes={:?} document={}",
            found.width,
            found.height,
            found.resolution_scale,
            found.BitmapPixels().map(|pixels| pixels.len()),
            found.IsDocumentImage()
        );
    }
    available.then_some(found)
}

fn IsPaintImageAvailable(image: &PaintImage) -> bool {
    let bitmap_storage_is_valid = image.BitmapPixels().is_none_or(|pixels| {
        (image.width as usize)
            .checked_mul(image.height as usize)
            .and_then(|pixels| pixels.checked_mul(4))
            == Some(pixels.len())
    });
    image.width != 0
        && image.height != 0
        && image.resolution_scale.is_finite()
        && image.resolution_scale > 0.0
        && bitmap_storage_is_valid
}

// Source: text_painter.cc:361-369,801-815. Decorations remain outside this
// state; shadows and glyph passes enter it independently in source paint order.
fn AppendTextFitTransform(
    context: &RefCell<PaintContext<'_>>,
    node: PaintObject<'_, '_>,
    phase: PaintPhase,
    scale: f64,
    text_origin: Offset,
    begin: bool,
) {
    if !scale.is_finite() || scale <= 0.0 {
        panic!("text-fit scale must be finite and positive");
    }
    if !begin {
        context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase,
                node_id: node.Fragment().map_or(0, |f| f.ViewNodeId()),
                ..Default::default()
            },
            node,
        );
        return;
    }
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kSave,
            phase,
            node_id: fragment.ViewNodeId(),
            ..Default::default()
        },
        node,
    );
    let transform = ComputeTextFitTransform(scale, text_origin);
    context.borrow_mut().Append(
        DisplayItem {
            r#type: DisplayItemType::kConcat,
            phase,
            node_id: fragment.ViewNodeId(),
            transform,
            ..Default::default()
        },
        node,
    );
}

// Blink: highlight_painter.cc:382-411,989-999 and text_painter.cc:468-506.
// Each glyph owns the characters up to the next logical cluster start.
// Snap the start of each paint range down to its containing cluster, keeping
// the original glyph positions and visual order (including RTL).
struct SelectionGlyphRange {
    selection: (u32, u32),
    selected_start: u32,
    trailing_start: u32,
    partial: bool,
}

impl SelectionGlyphRange {
    fn new<'a>(
        glyphs: impl Iterator<Item = &'a PaintGlyph>,
        selection: (u32, u32),
        text_end: u32,
    ) -> Self {
        let (start, end) = selection;
        let mut selected_start = 0;
        let mut trailing_start = if end == text_end { text_end } else { 0 };
        for glyph in glyphs {
            let index = glyph.character_index;
            if index <= start {
                selected_start = selected_start.max(index);
            }
            if index <= end {
                trailing_start = trailing_start.max(index);
            }
        }
        Self {
            selection,
            selected_start,
            trailing_start,
            partial: selected_start < start || trailing_start < end,
        }
    }

    fn Selected(&self, glyphs: &Arc<Vec<PaintGlyph>>) -> Option<Arc<Vec<PaintGlyph>>> {
        Self::Slice(glyphs, |index| index >= self.selected_start && index < self.selection.1)
    }

    fn Originating(&self, glyphs: &Arc<Vec<PaintGlyph>>) -> Option<Arc<Vec<PaintGlyph>>> {
        Self::Slice(glyphs, |index| index < self.selection.0 || index >= self.trailing_start)
    }

    fn Slice(
        glyphs: &Arc<Vec<PaintGlyph>>,
        include: impl Fn(u32) -> bool,
    ) -> Option<Arc<Vec<PaintGlyph>>> {
        if glyphs.iter().all(|glyph| include(glyph.character_index)) {
            return Some(Arc::clone(glyphs));
        }
        let kept: Vec<_> = glyphs
            .iter()
            .filter(|glyph| include(glyph.character_index))
            .cloned()
            .collect();
        (!kept.is_empty()).then(|| Arc::new(kept))
    }
}

// Source: highlight_painter.cc:952-986,1112-1131. For ordinary horizontal
// text, retain the line-relative range through stroke inflation and the
// fragment-edge ink-overflow adjustments, then apply ClipToPartRect's source
// unit/non-unit used-font block offset and height.
fn SelectionGlyphClipRect(
    rect: PaintRect,
    line_relative_range: Option<PaintRect>,
    stroke_width: f64,
    selection: (u32, u32),
    fragment_range: Option<(u32, u32)>,
    ink_overflow: Option<paint_input_types::FragmentPaintRect>,
    item: Option<&layout::result::FragmentItem>,
    physical_box_offset: Offset,
    physical_box_size: Size,
) -> PaintRect {
    let stroke_outset = (stroke_width / 2.0).ceil().max(0.0);
    let fallback = || PaintRect {
        x: rect.x - stroke_outset,
        y: rect.y - stroke_outset,
        width: rect.width + stroke_outset * 2.0,
        height: rect.height + stroke_outset * 2.0,
    };
    let (
        Some(item),
        Some(ink_overflow),
        Some((fragment_start, fragment_end)),
        Some(line_relative_range),
    ) = (item, ink_overflow, fragment_range, line_relative_range)
    else {
        return fallback();
    };
    if item.IsSvgText() {
        return fallback();
    }

    // highlight_painter.cc:50-60,1065-1069: the range comes from source
    // ShapeResult positions in line-relative space, then reuses the physical
    // text-box origin as its line-relative origin.
    let mut line_rect = LineRelativeRect::Create(
        &PhysicalRect::new(
            PhysicalOffset::new(
                LayoutUnit::from_f64(line_relative_range.x),
                LayoutUnit::from_f64(line_relative_range.y),
            ),
            PhysicalSize::new(
                LayoutUnit::from_f64(line_relative_range.width),
                LayoutUnit::from_f64(line_relative_range.height),
            ),
        ),
        None,
    );
    line_rect.Inflate(LayoutUnit::FromFloatCeil(stroke_width as f32 / 2.0));
    if selection.0 == fragment_start {
        line_rect.AdjustLineStartToInkOverflow(item);
    }
    if selection.1 == fragment_end {
        line_rect.AdjustLineEndToInkOverflow(item);
    }
    let mut line_rect = line_rect.EnclosingLineRelativeRect();
    let used_font = item.GetUsedFont();
    let scale = f64::from(used_font.ScalingFactor());
    if scale != 1.0 {
        let primary = used_font.PrimaryFont();
        if primary.is_null() {
            return fallback();
        }
        let unscaled_ascent = f64::from(unsafe { &*primary }.GetFontMetrics().FloatAscent());
        let local_y_scaled = item.InkOverflowRect().Y().ToDouble();
        line_rect.offset.line_over +=
            LayoutUnit::from_f64(local_y_scaled / scale - unscaled_ascent * (1.0 - scale));
        line_rect.size.block_size /= scale as f32;
    } else {
        line_rect.offset.line_over += LayoutUnit::from_f64(ink_overflow.offset.y);
    }
    let line_rect = line_rect.ToRectF();
    let physical = if item.IsHorizontal() {
        line_rect
    } else {
        let rotation = TextWritingModeRotation(
            item.GetWritingMode(),
            physical_box_offset,
            physical_box_size,
        );
        rotation.MapRect(line_rect)
    };
    PaintRect {
        x: f64::from(physical.x()),
        y: f64::from(physical.y()),
        width: f64::from(physical.width()),
        height: f64::from(physical.height()),
    }
}

// Source: text_painter.cc:474-488; shadow_list.cc:39-52;
// shadow_data.cc:32-43. Keep the original selection rect and take the maximum
// non-inset raster outset on each side across the complete shadow list of the
// ::selection painting style (HighlightStyleUtils::HighlightPaintingStyle).
fn AdjustRectForShadow(
    mut rect: PaintRect,
    shadows: impl Iterator<Item = paint_input_types::layout_input::PaintShadow>,
) -> PaintRect {
    let mut left: f64 = 0.0;
    let mut right: f64 = 0.0;
    let mut top: f64 = 0.0;
    let mut bottom: f64 = 0.0;
    for shadow in shadows {
        if shadow.inset {
            continue;
        }
        let blur_and_spread = (1.5 * shadow.blur_radius).ceil() + shadow.spread;
        left = left.max(blur_and_spread - shadow.offset.x);
        right = right.max(blur_and_spread + shadow.offset.x);
        top = top.max(blur_and_spread - shadow.offset.y);
        bottom = bottom.max(blur_and_spread + shadow.offset.y);
    }
    rect.x -= left;
    rect.y -= top;
    rect.width += left + right;
    rect.height += top + bottom;
    rect
}

// Source: text_painter.cc:361-369.
fn ComputeTextFitTransform(scale: f64, text_origin: Offset) -> TransformMatrix {
    let mut transform = TransformMatrix::default();
    transform.values[0] = scale;
    transform.values[5] = scale;
    transform.values[12] = text_origin.x - scale * text_origin.x;
    transform.values[13] = text_origin.y - scale * text_origin.y;
    transform
}

fn TextWritingModeTransform(
    node: PaintObject<'_, '_>,
    writing_mode: WritingMode,
    physical_box_offset: Offset,
) -> TransformMatrix {
    if writing_mode == WritingMode::kHorizontalTb {
        return TransformMatrix::default();
    }
    let size = node
        .Fragment()
        .expect("paint tree node has a fragment")
        .ViewSize();
    let writing_mode = match writing_mode {
        WritingMode::kHorizontalTb => StyleWritingMode::kHorizontalTb,
        WritingMode::kVerticalRl => StyleWritingMode::kVerticalRl,
        WritingMode::kVerticalLr => StyleWritingMode::kVerticalLr,
        WritingMode::kSidewaysLr => StyleWritingMode::kSidewaysLr,
    };
    let rotation = TextWritingModeRotation(writing_mode, physical_box_offset, size);
    let mut transform = TransformMatrix::default();
    transform.values[0] = rotation.A();
    transform.values[1] = rotation.B();
    transform.values[4] = rotation.C();
    transform.values[5] = rotation.D();
    transform.values[12] = rotation.E();
    transform.values[13] = rotation.F();
    transform
}

// text_fragment_painter.cc:383-393. The line box shares its origin between
// physical and line-relative spaces. Chromium callers retain the five-valued
// mode, so LineRelativeRect also preserves the sideways-lr distinction.
fn TextWritingModeRotation(
    writing_mode: StyleWritingMode,
    physical_box_offset: Offset,
    physical_box_size: Size,
) -> AffineTransform {
    let physical_box = PhysicalRect::new(
        PhysicalOffset::new(
            LayoutUnit::from_f64(physical_box_offset.x),
            LayoutUnit::from_f64(physical_box_offset.y),
        ),
        PhysicalSize::new(
            LayoutUnit::from_f64(physical_box_size.width),
            LayoutUnit::from_f64(physical_box_size.height),
        ),
    );
    LineRelativeRect::CreateFromLineBox(&physical_box, false)
        .ComputeRelativeToPhysicalTransform(writing_mode)
}

fn RootSpaceTextTransform(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> TransformMatrix {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    let Some(svg) = fragment.SvgTextPaint() else {
        return TransformMatrix::default();
    };
    if !svg.has_transform {
        return TransformMatrix::default();
    }
    let paint_offset = FragmentPaintOffset(node, fragment_data);
    let local = MultiplyTransforms(
        &TranslationTransform(paint_offset.x, paint_offset.y),
        &MultiplyTransforms(
            &svg.local_transform,
            &TranslationTransform(-paint_offset.x, -paint_offset.y),
        ),
    );
    if svg.scaling_factor == 1.0 {
        return local;
    }
    if !svg.scaling_factor.is_finite() || svg.scaling_factor <= 0.0 {
        panic!("SVG text scaling factor must be positive");
    }
    let mut scale = TransformMatrix::default();
    scale.values[0] = 1.0 / svg.scaling_factor;
    scale.values[5] = 1.0 / svg.scaling_factor;
    MultiplyTransforms(&scale, &local)
}

#[cfg(test)]
mod background_attachment_tests {
    use std::cell::RefCell;
    use std::sync::Arc;

    use layout::result::FragmentKind;
    use layout::result::{FragmentPaintData, GapRule, GapRulePaintData, GapRuleSide, PageBackgroundPaintData, PageContainerBackgroundPaintData, ReplacedContentPaintData, ScrollContainerPaintData, TextCombineEmphasisPaintData, TextCombinePaintData};
    use paint_input_types::{FragmentPaintRect, PaintGlyph, PaintResources};
    use layout::values::{Display, NodeKind, ViewportGeometry};
    use paint_input_types::layout_input::{
        BorderLineStyle, Edges, Offset, PaintImage, PaintShadow, Size,
    };
    use paint_input_types::layout_input_types::{Color, IntSize};
    use paint_input_types::paint_input::{BackgroundAttachment, BackgroundBox, BackgroundImageLayer};
    use layout::result::SelectionState;

    use crate::geometry_mapper::TranslationTransform;
    use crate::paint_info::PaintInfo;
    use crate::pre_paint_tree_walk::PaintTreeNode;
    use crate::{PaintPhase, PaintRect};

    use super::{
        AdjustRectForShadow, BackgroundBleedAvoidance, BackgroundBoxRectWithin,
        BackgroundPositioningBoxRect, BackgroundStyleForPainting,
        BaseBackgroundColor, BorderEdgeObscuresBackground, BoxFragmentPainter, BuildBackplates,
        CanvasBackgroundPaintState, CanvasBackgroundPositioningBoxRect,
        CanvasBackgroundPositioningBoxRectInState, CanvasBackgroundRectInState,
        ComputeTextFitTransform, CropBackgroundSourceRect, EffectiveBackgroundAttachment,
        FixedBackgroundPositioningArea, GetHitTestOpaqueness, ImageDecodingModeForPainting,
        IsPaintImageAvailable, IsVisibleToPaint, LocalBackgroundBorderRect,
        MissingImagePlaceholderRect, PaintsCaretAfterChildren,
        PaintsCaretBeforeChildren, PaintsOverflowControlsBeforeContents,
        PaintsSelfOutlineAfterChildren, PaintsSelfOutlineBeforeChildren, PaintsTextInPhase,
        PixelSnappedBorderBoxRect, ResolveBackgroundDestinationRects,
        ScrollingBackgroundVisualRect, ShouldForceWhiteBackgroundForPrintEconomy,
        ShouldRecordHitTestData, ShouldRecordScrollHitTestDataForPaint,
        ShouldSkipPaintUnderInvalidationChecking, SelectionGlyphRange, SvgSpriteVisualRect,
        TextColorForWhiteBackground, UpdateImagePaintedRect, UseCachedImageDrawingIfPossible,
        UsedBackgroundGeometryBox,
    };

    #[test]
    fn border_box_metadata_pixel_snaps_fractional_paint_offset() {
        let mut node = PaintTreeNode::default();
        node.paint_offset = Offset { x: -0.25, y: 0.0 };
        assert_eq!(
            PixelSnappedBorderBoxRect(
                crate::paint_object::PaintObject::Fixture(&node),
                None,
                Size {
                    width: 200.0,
                    height: 36.0,
                },
            ),
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: 200.0,
                height: 36.0,
            }
        );
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn print_economy_darkens_near_white_text_and_honors_background_setting() {
        let adjusted = TextColorForWhiteBackground(Color {
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            alpha: 0.4,
        });
        assert_eq!(adjusted.red, 171.0 / 255.0);
        assert_eq!(adjusted.green, 171.0 / 255.0);
        assert_eq!(adjusted.blue, 171.0 / 255.0);
        assert_eq!(adjusted.alpha, 0.4);
        let black = Color {
            alpha: 1.0,
            ..Default::default()
        };
        assert_eq!(TextColorForWhiteBackground(black), black);

        let mut fragment = FragmentPaintData::default();
        fragment.paint.is_printing = true;
        assert!(ShouldForceWhiteBackgroundForPrintEconomy(&fragment));
        fragment.paint.should_print_backgrounds = true;
        assert!(!ShouldForceWhiteBackgroundForPrintEconomy(&fragment));
        fragment.paint.should_print_backgrounds = false;
        assert!(!ShouldForceWhiteBackgroundForPrintEconomy(&fragment));
    }

    #[test]
    fn printing_suppresses_only_the_white_base_background() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.is_printing = true;
        fragment.resources = Some(Arc::new(PaintResources::default()));
        assert_eq!(BaseBackgroundColor(&fragment, fragment.resources.as_deref()), None);

        Arc::make_mut(fragment.resources.as_mut().unwrap()).base_background_color = Color {
            red: 0.25,
            green: 0.5,
            blue: 0.75,
            alpha: 1.0,
        };
        assert_eq!(
            BaseBackgroundColor(&fragment, fragment.resources.as_deref()),
            Some(Color {
                red: 0.25,
                green: 0.5,
                blue: 0.75,
                alpha: 1.0,
            })
        );

        Arc::make_mut(fragment.resources.as_mut().unwrap())
            .base_background_color
            .alpha = 0.0;
        assert_eq!(BaseBackgroundColor(&fragment, fragment.resources.as_deref()), None);
    }

    #[test]
    fn box_under_invalidation_cache_skip_policy_matches_source_cases() {
        use layout::result::FormControlPaintData;
        use layout_style::style::appearance::AppearanceValue;

        let mut fragment = FragmentPaintData::default();
        assert!(!ShouldSkipPaintUnderInvalidationChecking(&fragment));

        fragment
            
            .pre_paint_invalidation
            .should_delay_full_paint_invalidation = true;
        assert!(ShouldSkipPaintUnderInvalidationChecking(&fragment));
        fragment
            
            .pre_paint_invalidation
            .should_delay_full_paint_invalidation = false;

        fragment.paint.form_control = Some(Arc::new(FormControlPaintData {
            appearance: AppearanceValue::kMediaSlider,
            ..FormControlPaintData::default()
        }));
        assert!(ShouldSkipPaintUnderInvalidationChecking(&fragment));

        fragment.paint.form_control = Some(Arc::new(FormControlPaintData {
            appearance: AppearanceValue::kProgressBar,
            is_progress: true,
            indeterminate: true,
            ..FormControlPaintData::default()
        }));
        assert!(ShouldSkipPaintUnderInvalidationChecking(&fragment));

        fragment.paint.form_control = Some(Arc::new(FormControlPaintData {
            appearance: AppearanceValue::kProgressBar,
            is_progress: false,
            indeterminate: true,
            ..FormControlPaintData::default()
        }));
        assert!(!ShouldSkipPaintUnderInvalidationChecking(&fragment));
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn delayed_box_background_is_repainted_uncacheably_under_invalidation_checking() {
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;

        let mut fragment = FragmentPaintData::default();
        fragment.node_id = 23;
        fragment.size = Size {
            width: 30.0,
            height: 20.0,
        };
        fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            size: fragment.ViewSize(),
            ..FragmentPaintRect::default()
        });
        fragment.paint.establishes_paint_state = true;
        fragment.paint.has_source = true;
        fragment.paint.has_background = true;
        fragment.paint.display_item_client_id = 23;
        fragment.paint.display_item_client_is_cacheable = true;
        fragment.paint.display_item_client_invalidation_reason =
            Some(foundation::PaintInvalidationReason::kNone);
        fragment
            
            .pre_paint_invalidation
            .should_delay_full_paint_invalidation = true;

        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            context
                .borrow_mut()
                .SetPaintUnderInvalidationCheckingForTesting(true);
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }

        let access = crate::artifact_access::artifact_access();
        let background = recording
            .display_items.get(&access)
            .iter()
            .find(|item| item.draws_content)
            .expect("box decoration background drawing");
        assert!(!background.is_cacheable);
        assert_eq!(
            background.paint_invalidation_reason,
            Some(foundation::PaintInvalidationReason::kUncacheable)
        );
    }

    #[test]
    fn page_background_geometry_uses_the_stitched_document_and_page_offset() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.is_page_border_box = true;
        fragment.paint.page_document_background_geometry = Some(PageBackgroundPaintData {
            positioning_size: Size {
                width: 600.0,
                height: 900.0,
            },
            positioning_area_offset: Offset { x: 20.0, y: 400.0 },
            border: Edges {
                top: 7.0,
                right: 11.0,
                bottom: 13.0,
                left: 5.0,
            },
            padding: Edges {
                top: 3.0,
                right: 4.0,
                bottom: 6.0,
                left: 2.0,
            },
            has_background_fixed_to_viewport: false,
        });
        let mut node = PaintTreeNode::default();
        node.paint_offset = Offset { x: 100.0, y: 200.0 };
        node.SetOwnedFragmentForTesting(&fragment);

        assert_eq!(
            BackgroundPositioningBoxRect(crate::paint_object::PaintObject::Fixture(&node), None, crate::TestPainters(), BackgroundBox::kBorderBox),
            PaintRect {
                x: 80.0,
                y: -200.0,
                width: 600.0,
                height: 900.0,
            }
        );
        assert_eq!(
            BackgroundPositioningBoxRect(crate::paint_object::PaintObject::Fixture(&node), None, crate::TestPainters(), BackgroundBox::kPaddingBox),
            PaintRect {
                x: 85.0,
                y: -193.0,
                width: 584.0,
                height: 880.0,
            }
        );
        assert_eq!(
            BackgroundPositioningBoxRect(crate::paint_object::PaintObject::Fixture(&node), None, crate::TestPainters(), BackgroundBox::kContentBox),
            PaintRect {
                x: 87.0,
                y: -190.0,
                width: 578.0,
                height: 871.0,
            }
        );

        let fixed = BackgroundImageLayer {
            attachment: BackgroundAttachment::kFixed,
            ..BackgroundImageLayer::default()
        };
        assert_eq!(
            EffectiveBackgroundAttachment(crate::paint_object::PaintObject::Fixture(&node), &fixed),
            BackgroundAttachment::kScroll
        );
        node.fragment
            .as_mut()
            .unwrap()
            .paint
            .page_document_background_geometry
            .as_mut()
            .unwrap()
            .has_background_fixed_to_viewport = true;
        assert_eq!(
            EffectiveBackgroundAttachment(crate::paint_object::PaintObject::Fixture(&node), &fixed),
            BackgroundAttachment::kFixed
        );
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn page_container_background_uses_page_border_geometry_and_page_clip() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintRecording};

        let page_color = Color {
            red: 0.2,
            green: 0.4,
            blue: 0.6,
            alpha: 1.0,
        };
        let mut fragment = FragmentPaintData::default();
        fragment.node_id = 37;
        fragment.size = Size {
            width: 800.0,
            height: 1000.0,
        };
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_page_container = true;
        fragment.resources = Some(Arc::new(PaintResources {
            paints_opaque_base_background: false,
            ..PaintResources::default()
        }));
        fragment.paint.page_container_background_geometry =
            Some(PageContainerBackgroundPaintData {
                positioning_size: Size {
                    width: 620.0,
                    height: 1800.0,
                },
                root_element_paint_offset: Offset { x: 30.0, y: 40.0 },
                positioning_box_offset: Offset { x: 90.0, y: 120.0 },
                border: Edges {
                    top: 7.0,
                    right: 11.0,
                    bottom: 13.0,
                    left: 5.0,
                },
                padding: Edges {
                    top: 3.0,
                    right: 4.0,
                    bottom: 6.0,
                    left: 2.0,
                },
                has_background_fixed_to_viewport: false,
            });
        let mut node = PaintTreeNode::default();
        node.paint_offset = Offset { x: 10.0, y: 20.0 };
        node.SetOwnedFragmentForTesting(&fragment);

        assert_eq!(
            BackgroundPositioningBoxRect(crate::paint_object::PaintObject::Fixture(&node), None, crate::TestPainters(), BackgroundBox::kBorderBox),
            PaintRect {
                x: 120.0,
                y: 160.0,
                width: 620.0,
                height: 1800.0,
            }
        );
        assert_eq!(
            BackgroundPositioningBoxRect(crate::paint_object::PaintObject::Fixture(&node), None, crate::TestPainters(), BackgroundBox::kContentBox),
            PaintRect {
                x: 127.0,
                y: 170.0,
                width: 598.0,
                height: 1771.0,
            }
        );
        let fixed = BackgroundImageLayer {
            attachment: BackgroundAttachment::kFixed,
            ..BackgroundImageLayer::default()
        };
        assert_eq!(
            EffectiveBackgroundAttachment(crate::paint_object::PaintObject::Fixture(&node), &fixed),
            BackgroundAttachment::kScroll
        );

        let mut recording = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }
        let draw = recording
            .items
            .iter()
            .find(|item| item.r#type == DisplayItemType::kDrawRect)
            .expect("@page background drawing");
        assert_eq!(draw.color, page_color);
        assert_eq!(
            draw.rect,
            PaintRect {
                x: 10.0,
                y: 20.0,
                width: 800.0,
                height: 1000.0,
            }
        );

        node.fragment
            .as_mut()
            .unwrap()
            .paint
            .page_container_background_geometry
            .as_mut()
            .unwrap()
            .positioning_size = Size::default();
        node.fragment.as_mut().unwrap().resources = Some(Arc::new(PaintResources::default()));
        let mut fallback_recording = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut fallback_recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }
        let fallback_draws = fallback_recording
            .items
            .iter()
            .filter(|item| item.r#type == DisplayItemType::kDrawRect)
            .collect::<Vec<_>>();
        assert_eq!(fallback_draws.len(), 1);
        assert_eq!(
            fallback_draws[0].color,
            Color {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
                alpha: 1.0,
            }
        );
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn paginated_root_does_not_paint_its_canvas_background() {
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;

        let mut fragment = FragmentPaintData::default();
        fragment.kind = FragmentKind::kBox;
        fragment.size = Size {
            width: 800.0,
            height: 1000.0,
        };
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_layout_view = true;
        fragment.paint.is_paginated_root = true;
        fragment.resources = Some(Arc::new(PaintResources {
            paints_opaque_base_background: true,
            ..PaintResources::default()
        }));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.is_root = true;

        let mut recording = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }
        assert!(recording.items.is_empty());
        assert!(recording.display_items.get(&crate::artifact_access::artifact_access()).is_empty());
    }

    #[test]
    fn print_economy_and_forced_colors_rewrite_background_sources() {
        use crate::box_painter_base::BackgroundForPaintingForStyle;
        use layout_style::css::style_color::StyleColor;
        use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};

        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        // The initial print-color-adjust is economy and forced-color-adjust
        // is auto (the BoxPainterBase::FillLayerInfo inputs).
        let style_with = |background: foundation::Color, force_dark: bool| {
            let mut builder = ComputedStyleBuilder::from_style(initial);
            builder.SetBackgroundColor(&StyleColor::from_color(background));
            if force_dark {
                builder.SetDarkColorScheme(true);
                builder.SetColorSchemeForced(true);
            }
            unsafe { &*builder.TakeStyle() }
        };
        let translucent = style_with(foundation::Color::FromRGBAFloat(0.2, 0.4, 0.6, 0.5), false);
        let transparent = style_with(foundation::Color::FromRGBAFloat(0.0, 0.0, 0.0, 0.0), false);

        let mut fragment = FragmentPaintData::default();
        fragment.paint.is_printing = true;
        let (color, paints_images) = BackgroundForPaintingForStyle(&fragment, translucent, false);
        assert_eq!(
            color,
            Color {
                red: 1.0,
                green: 1.0,
                blue: 1.0,
                alpha: 1.0,
            }
        );
        assert!(!paints_images);

        let (color, paints_images) = BackgroundForPaintingForStyle(&fragment, transparent, false);
        assert_eq!(color.alpha, 0.0);
        assert!(!paints_images);

        fragment.paint.is_page_border_box = true;
        let (color, paints_images) = BackgroundForPaintingForStyle(&fragment, translucent, false);
        assert_eq!(color, Color::default());
        assert!(!paints_images);
        fragment.paint.is_page_border_box = false;

        fragment.paint.should_print_backgrounds = true;
        let (color, paints_images) = BackgroundForPaintingForStyle(&fragment, transparent, false);
        assert_eq!(color.alpha, 0.0);
        assert!(paints_images);

        fragment.paint.in_forced_colors_mode = true;
        fragment.paint.box_fragment_is_inline_box = true;
        let (_, paints_images) = BackgroundForPaintingForStyle(&fragment, transparent, false);
        assert!(!paints_images);
        fragment.paint.box_fragment_is_inline_box = false;
        let (_, paints_images) = BackgroundForPaintingForStyle(&fragment, transparent, false);
        assert!(paints_images);

        fragment.paint.in_forced_colors_mode = false;
        let white = style_with(foundation::Color::FromRGBAFloat(1.0, 1.0, 1.0, 0.5), true);
        let (color, _) = BackgroundForPaintingForStyle(&fragment, white, false);
        assert!((color.red - 18.0 / 255.0).abs() < 0.00001);
        assert_eq!(color.alpha, 0.5);
        let (color, _) = BackgroundForPaintingForStyle(&fragment, white, true);
        assert!(
            (color.red - 1.0).abs() < 0.00001,
            "the auto-dark pause leaves the color"
        );
    }

    #[test]
    fn background_image_admission_checks_renderability_and_privacy_origin() {
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;
        use image_resource::{PaintImage, PaintImageContent};
        use paint_artifact::paint_flags::PaintFlag;

        let mut fragment = FragmentPaintData::default();
        fragment.resources = Some(Arc::new(PaintResources {
            images: vec![PaintImage {
                id: 7,
                width: 1,
                height: 1,
                is_cors_same_origin: false,
                content: PaintImageContent::bitmap(vec![0, 0, 0, 255]),
                ..Default::default()
            }].into(),
            ..Default::default()
        }));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let ordinary = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
        let private = PaintInfo::new_with_flags(
            &context,
            PaintPhase::kSelfBlockBackgroundOnly,
            false,
            PaintFlag::kPrivacyPreserving,
        );
        let painter = BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context);
        let mut layer = BackgroundImageLayer {
            resource_id: 7,
            can_render: true,
            ..Default::default()
        };
        assert!(painter.CanPaintBackgroundImage(&layer, &ordinary));
        assert!(!painter.CanPaintBackgroundImage(&layer, &private));
        layer.can_render = false;
        assert!(!painter.CanPaintBackgroundImage(&layer, &ordinary));
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn background_destination_contracts_only_obscuring_border_edges() {
        let opaque = Color {
            alpha: 1.0,
            ..Color::default()
        };
        let mut fragment = FragmentPaintData::default();
        fragment.paint.border = Edges {
            top: 1.2,
            right: 2.2,
            bottom: 4.0,
            left: 3.4,
        };
        fragment.paint.border_styles = [
            BorderLineStyle::kSolid,
            BorderLineStyle::kDashed,
            BorderLineStyle::kDouble,
            BorderLineStyle::kGroove,
        ];
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.pixel_snap_scale = 1.0;
        let layer = BackgroundImageLayer {
            clip: BackgroundBox::kBorderBox,
            ..BackgroundImageLayer::default()
        };

        let destination = ResolveBackgroundDestinationRects(
            crate::paint_object::PaintObject::Fixture(&node),
            None,
            &layer,
            PaintPhase::kSelfBlockBackgroundOnly,
            paint_input_types::paint_input::BackgroundAttachment::kScroll,
            PaintRect {
                x: 0.25,
                y: 0.25,
                width: 100.0,
                height: 80.0,
            },
            false,
        );

        assert_eq!(
            destination.unsnapped,
            PaintRect {
                x: 3.65,
                y: 1.45,
                width: 96.6,
                height: 78.8,
            }
        );
        assert_eq!(
            destination.snapped,
            PaintRect {
                x: 4.0,
                y: 1.0,
                width: 96.0,
                height: 79.0,
            }
        );
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn background_destination_rejects_unsafe_border_derived_adjustment() {
        let opaque = Color {
            alpha: 1.0,
            ..Color::default()
        };
        let mut fragment = FragmentPaintData::default();
        fragment.paint.border = Edges {
            top: 5.0,
            right: 5.0,
            bottom: 5.0,
            left: 5.0,
        };
        fragment.paint.border_styles = [BorderLineStyle::kSolid; 4];
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let layer = BackgroundImageLayer {
            clip: BackgroundBox::kBorderBox,
            ..BackgroundImageLayer::default()
        };
        let rect = PaintRect {
            x: 0.25,
            y: 0.25,
            width: 20.0,
            height: 20.0,
        };

        let destination = ResolveBackgroundDestinationRects(
            crate::paint_object::PaintObject::Fixture(&node),
            None,
            &layer,
            PaintPhase::kSelfBlockBackgroundOnly,
            paint_input_types::paint_input::BackgroundAttachment::kScroll,
            rect,
            true,
        );
        assert_eq!(destination.unsnapped, rect);
        assert_eq!(destination.snapped, node.PixelSnappedRect(&rect));
    }

    #[test]
    fn background_geometry_aliases_and_subset_crop_match_chromium() {
        assert_eq!(
            UsedBackgroundGeometryBox(BackgroundBox::kFillBox),
            BackgroundBox::kContentBox
        );
        assert_eq!(
            UsedBackgroundGeometryBox(BackgroundBox::kStrokeBox),
            BackgroundBox::kBorderBox
        );
        assert!(BorderEdgeObscuresBackground(
            true,
            2.0,
            Color {
                alpha: 1.0,
                ..Color::default()
            },
            BorderLineStyle::kDouble,
        ));
        assert!(!BorderEdgeObscuresBackground(
            true,
            3.0,
            Color {
                alpha: 1.0,
                ..Color::default()
            },
            BorderLineStyle::kDouble,
        ));
        assert_eq!(
            CropBackgroundSourceRect(
                PaintRect {
                    width: 200.0,
                    height: 100.0,
                    ..PaintRect::default()
                },
                PaintRect {
                    x: 10.0,
                    y: 20.0,
                    width: 100.0,
                    height: 50.0,
                },
                PaintRect {
                    x: 20.0,
                    y: 25.0,
                    width: 50.0,
                    height: 25.0,
                },
                PaintRect {
                    x: 20.0,
                    y: 25.0,
                    width: 50.0,
                    height: 25.0,
                },
                Size {
                    width: 100.0,
                    height: 50.0,
                },
            ),
            PaintRect {
                x: 20.0,
                y: 10.0,
                width: 100.0,
                height: 50.0,
            }
        );
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn forced_dark_box_shadow_records_the_inverted_background_role_color() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintRecording};

        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 40.0,
            height: 40.0,
        };
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());

        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context)
            .PaintBoxShadows(PaintPhase::kSelfBlockBackgroundOnly, false);

        drop(context);
        let shadow = recording
            .items
            .iter()
            .find(|item| item.r#type == DisplayItemType::kDrawBoxShadow)
            .expect("box shadow draw");
        assert!((shadow.color.red - 18.0 / 255.0).abs() < 0.00001);
        assert_eq!(shadow.color.alpha, 0.5);
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn gap_rules_preserve_resolved_overlap_order_and_snap_in_paint_space() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintRecording};

        let first_color = Color {
            red: 1.0,
            alpha: 1.0,
            ..Default::default()
        };
        let second_color = Color {
            blue: 1.0,
            alpha: 1.0,
            ..Default::default()
        };
        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 80.0,
            height: 60.0,
        };
        fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            offset: Offset::default(),
            size: fragment.ViewSize(),
        });
        fragment.paint.gap_rules = Some(Arc::new(GapRulePaintData {
            rules: vec![
                GapRule {
                    offset: Offset { x: 9.2, y: 1.2 },
                    size: Size {
                        width: 2.0,
                        height: 30.0,
                    },
                    color: first_color,
                    line_style: BorderLineStyle::kSolid,
                    side: GapRuleSide::Left,
                },
                GapRule {
                    offset: Offset { x: 1.2, y: 19.2 },
                    size: Size {
                        width: 40.0,
                        height: 3.0,
                    },
                    color: second_color,
                    line_style: BorderLineStyle::kDashed,
                    side: GapRuleSide::Top,
                },
            ],
        }));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 0.4, y: 0.4 };
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());

        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context)
            .PaintGapRules(PaintPhase::kSelfBlockBackgroundOnly);
        drop(context);

        let rules = recording
            .items
            .iter()
            .filter(|item| {
                matches!(
                    item.r#type,
                    DisplayItemType::kDrawRect | DisplayItemType::kStrokeLine
                )
            })
            .collect::<Vec<_>>();
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[0].color, first_color);
        assert_eq!(rules[1].color, second_color);
        assert_eq!(
            rules[0].rect,
            PaintRect {
                x: 10.0,
                y: 2.0,
                width: 2.0,
                height: 30.0
            }
        );
        assert_eq!(rules[1].r#type, DisplayItemType::kStrokeLine);
        assert_eq!(rules[1].line_style, BorderLineStyle::kDashed);
        assert_eq!(rules[1].stroke_width, 3.0);
        assert_eq!(rules[1].dash_intervals, vec![6.0, 2.5]);
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle; gap decorations are read from the resident box"]
    fn gap_rule_decoration_admission_honors_the_paint_info_skip_flag() {
        use crate::box_decoration_data::BoxDecorationData;
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;

        let mut fragment = FragmentPaintData::default();
        fragment.paint.gap_rules = Some(Arc::new(GapRulePaintData::default()));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let mut paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
        assert!(BoxDecorationData::new(crate::paint_object::PaintObject::Fixture(&node), &paint_info).ShouldPaintGapDecorations());
        paint_info.SetSkipsGapDecorations(true);
        assert!(!BoxDecorationData::new(crate::paint_object::PaintObject::Fixture(&node), &paint_info).ShouldPaintGapDecorations());
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn gap_rule_box_side_lowers_double_and_groove_styles() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintRecording};

        let color = Color {
            red: 0.5,
            green: 0.5,
            blue: 0.5,
            alpha: 1.0,
        };
        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 100.0,
            height: 60.0,
        };
        fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            offset: Offset::default(),
            size: fragment.ViewSize(),
        });
        fragment.paint.gap_rules = Some(Arc::new(GapRulePaintData {
            rules: vec![
                GapRule {
                    offset: Offset { x: 4.0, y: 5.0 },
                    size: Size {
                        width: 30.0,
                        height: 5.0,
                    },
                    color,
                    line_style: BorderLineStyle::kDouble,
                    side: GapRuleSide::Top,
                },
                GapRule {
                    offset: Offset { x: 50.0, y: 5.0 },
                    size: Size {
                        width: 4.0,
                        height: 30.0,
                    },
                    color,
                    line_style: BorderLineStyle::kGroove,
                    side: GapRuleSide::Left,
                },
            ],
        }));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());

        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context)
            .PaintGapRules(PaintPhase::kSelfBlockBackgroundOnly);
        drop(context);

        let fills = recording
            .items
            .iter()
            .filter(|item| item.r#type == DisplayItemType::kDrawRect)
            .collect::<Vec<_>>();
        assert_eq!(fills.len(), 4);
        assert_eq!(fills[0].rect.height, 2.0);
        assert_eq!(fills[1].rect.y, 8.0);
        assert_eq!(fills[1].rect.height, 2.0);
        assert_eq!(fills[2].rect.width, 2.0);
        assert_eq!(fills[3].rect.width, 2.0);
        assert_ne!(fills[2].color, fills[3].color);
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn gap_rule_dots_use_source_endpoint_and_path_fitting_rules() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintRecording};

        let color = Color {
            red: 0.25,
            green: 0.5,
            blue: 0.75,
            alpha: 1.0,
        };
        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 80.0,
            height: 20.0,
        };
        fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            offset: Offset::default(),
            size: fragment.ViewSize(),
        });
        fragment.paint.gap_rules = Some(Arc::new(GapRulePaintData {
            rules: vec![
                GapRule {
                    offset: Offset { x: 2.0, y: 4.0 },
                    size: Size {
                        width: 8.0,
                        height: 1.0,
                    },
                    color,
                    line_style: BorderLineStyle::kDotted,
                    side: GapRuleSide::Top,
                },
                GapRule {
                    offset: Offset { x: 20.0, y: 4.0 },
                    size: Size {
                        width: 20.0,
                        height: 4.0,
                    },
                    color,
                    line_style: BorderLineStyle::kDotted,
                    side: GapRuleSide::Top,
                },
                GapRule {
                    offset: Offset { x: 50.0, y: 4.0 },
                    size: Size {
                        width: 20.0,
                        height: 2.0,
                    },
                    color,
                    line_style: BorderLineStyle::kDouble,
                    side: GapRuleSide::Top,
                },
            ],
        }));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());

        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context)
            .PaintGapRules(PaintPhase::kSelfBlockBackgroundOnly);
        drop(context);

        assert_eq!(recording.items.len(), 4);
        assert_eq!(recording.items[0].r#type, DisplayItemType::kDrawRect);
        assert_eq!(recording.items[0].rect.width, 2.0);
        assert_eq!(recording.items[0].rect.height, 1.0);
        assert_eq!(recording.items[1].r#type, DisplayItemType::kStrokeLine);
        assert_eq!(recording.items[1].rect.x, 5.0);
        assert_eq!(recording.items[1].rect.y, 4.5);
        assert_eq!(recording.items[1].rect.width, 5.0);
        assert_eq!(recording.items[1].dash_intervals, vec![1.0, 1.0]);
        assert!(!recording.items[1].round_cap);
        assert_eq!(recording.items[2].r#type, DisplayItemType::kStrokeLine);
        assert_eq!(recording.items[2].rect.x, 22.0);
        assert_eq!(recording.items[2].rect.width, 16.0);
        assert_eq!(
            recording.items[2].dash_intervals,
            vec![0.0, 7.989999771118164]
        );
        assert!(recording.items[2].round_cap);
        assert_eq!(recording.items[3].r#type, DisplayItemType::kDrawRect);
        assert_eq!(recording.items[3].line_style, BorderLineStyle::kSolid);
        assert_eq!(recording.items[3].rect.height, 2.0);
    }

    #[test]
    fn selection_slice_expands_a_partial_cluster_to_all_of_its_glyphs() {
        let glyphs = Arc::new(vec![
            PaintGlyph {
                id: 10,
                character_index: 0,
                ..Default::default()
            },
            PaintGlyph {
                id: 11,
                character_index: 1,
                ..Default::default()
            },
            PaintGlyph {
                id: 12,
                character_index: 1,
                ..Default::default()
            },
            PaintGlyph {
                id: 13,
                character_index: 3,
                ..Default::default()
            },
        ]);
        let range = SelectionGlyphRange::new(glyphs.iter(), (2, 3), 4);
        assert!(range.partial);
        assert!(Arc::ptr_eq(&range.Originating(&glyphs).unwrap(), &glyphs));
        let selected = range.Selected(&glyphs).unwrap();
        assert_eq!(
            selected.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![11, 12]
        );
        let range = SelectionGlyphRange::new(glyphs.iter(), (3, 4), 4);
        assert!(!range.partial);
        assert_eq!(range.Originating(&glyphs).unwrap().len(), 3);
        let selected = range.Selected(&glyphs).unwrap();
        assert_eq!(
            selected.iter().map(|glyph| glyph.id).collect::<Vec<_>>(),
            vec![13]
        );
    }

    #[test]
    fn selection_shadow_clip_uses_maximum_outset_on_each_side() {
        let rect = crate::PaintRect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
        };
        let shadows = vec![
            PaintShadow {
                offset: Offset { x: 4.0, y: 5.0 },
                ..Default::default()
            },
            PaintShadow {
                offset: Offset { x: -2.0, y: -3.0 },
                blur_radius: 2.0,
                ..Default::default()
            },
        ];
        let adjusted = AdjustRectForShadow(rect, shadows.into_iter());
        assert_eq!(
            adjusted,
            crate::PaintRect {
                x: 5.0,
                y: 14.0,
                width: 39.0,
                height: 51.0,
            }
        );
    }

    #[test]
    fn text_fit_transform_scales_around_the_text_origin() {
        let origin = Offset { x: 24.0, y: 40.0 };
        let transform = ComputeTextFitTransform(1.25, origin);
        assert_eq!(transform.values[0], 1.25);
        assert_eq!(transform.values[5], 1.25);
        assert_eq!(transform.values[12], -6.0);
        assert_eq!(transform.values[13], -10.0);
        assert_eq!(
            transform.values[0] * origin.x + transform.values[12],
            origin.x
        );
        assert_eq!(
            transform.values[5] * origin.y + transform.values[13],
            origin.y
        );
    }

    #[test]
    fn non_overlay_controls_precede_scrolling_background_only_in_background_phases() {
        use crate::PaintPhase;

        assert!(PaintsOverflowControlsBeforeContents(
            PaintPhase::kBlockBackground,
            false,
        ));
        assert!(PaintsOverflowControlsBeforeContents(
            PaintPhase::kSelfBlockBackgroundOnly,
            false,
        ));
        assert!(!PaintsOverflowControlsBeforeContents(
            PaintPhase::kForeground,
            false,
        ));
        assert!(!PaintsOverflowControlsBeforeContents(
            PaintPhase::kBlockBackground,
            true,
        ));
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn hidden_for_paint_and_css_visibility_are_distinct_for_table_parts() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.display = Display::kBlock;
        assert!(!IsVisibleToPaint(&fragment));

        fragment.paint.display = Display::kTableRow;
        assert!(IsVisibleToPaint(&fragment));
        fragment.paint.display = Display::kTableSection;
        assert!(IsVisibleToPaint(&fragment));
        fragment.paint.display = Display::kTableColumn;
        assert!(IsVisibleToPaint(&fragment));

        fragment.paint.hidden = true;
        assert!(!IsVisibleToPaint(&fragment));
        assert!(!IsVisibleToPaint(&fragment));
    }

    #[test]
    fn text_item_phase_admission_matches_box_fragment_painter() {
        assert!(PaintsTextInPhase(PaintPhase::kForeground));
        assert!(PaintsTextInPhase(PaintPhase::kSelectionDragImage));
        assert!(PaintsTextInPhase(PaintPhase::kTextClip));
        assert!(PaintsTextInPhase(PaintPhase::kMask));
        assert!(!PaintsTextInPhase(PaintPhase::kBlockBackground));
        assert!(!PaintsTextInPhase(PaintPhase::kForcedColorsModeBackplate));
        assert!(!PaintsTextInPhase(PaintPhase::kOutline));
    }

    #[test]
    fn fragment_admission_uses_filtered_ink_overflow_and_keeps_paginated_root() {
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;

        let filtered = FragmentPaintRect {
            offset: Offset { x: 10.0, y: 10.0 },
            size: Size {
                width: 20.0,
                height: 20.0,
            },
        };
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);

        let mut fragment = FragmentPaintData::default();
        fragment.paint.filtered_ink_overflow = Some(filtered);
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.self_cull_rect = Some(crate::PaintRect {
            x: 100.0,
            y: 100.0,
            width: 10.0,
            height: 10.0,
        });
        assert!(!BoxFragmentPainter::ShouldPaintFragment(crate::paint_object::PaintObject::Fixture(&node), &paint_info));

        let mut paginated_fragment = FragmentPaintData::default();
        paginated_fragment.paint.filtered_ink_overflow = Some(filtered);
        paginated_fragment.paint.is_paginated_root = true;
        let mut paginated_node = PaintTreeNode::default();
        paginated_node.SetOwnedFragmentForTesting(&paginated_fragment);
        paginated_node.self_cull_rect = node.self_cull_rect;
        assert!(BoxFragmentPainter::ShouldPaintFragment(
            crate::paint_object::PaintObject::Fixture(&paginated_node),
            &paint_info
        ));
    }

    #[test]
    fn child_admission_uses_contents_paint_info_and_source_item_offset() {
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;
        use paint_artifact::CullRect;

        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new_with_cull(
            &context,
            CullRect::FromRect(crate::PaintRect {
                x: 29.0,
                y: 39.0,
                width: 4.0,
                height: 4.0,
            }),
            PaintPhase::kForeground,
        );
        let mut fragment = FragmentPaintData::default();
        fragment.paint.ink_overflow = Some(FragmentPaintRect {
            offset: Offset { x: 10.0, y: 10.0 },
            size: Size {
                width: 2.0,
                height: 2.0,
            },
        });
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 20.0, y: 30.0 };
        assert!(BoxFragmentPainter::ChildIntersectsCullRect(
            crate::paint_object::PaintObject::Fixture(&node),
            &paint_info
        ));

        node.paint_offset = Offset { x: 100.0, y: 100.0 };
        assert!(!BoxFragmentPainter::ChildIntersectsCullRect(
            crate::paint_object::PaintObject::Fixture(&node),
            &paint_info
        ));

        let mut line_break = FragmentPaintData::default();
        line_break.paint.ink_overflow = fragment.ViewInkOverflow();
        line_break.paint.is_line_break = true;
        let mut line_break_node = PaintTreeNode::default();
        line_break_node.SetOwnedFragmentForTesting(&line_break);
        line_break_node.paint_offset = node.paint_offset;
        assert!(BoxFragmentPainter::ChildIntersectsCullRect(
            crate::paint_object::PaintObject::Fixture(&line_break_node),
            &paint_info
        ));
    }

    #[test]
    fn line_child_cull_rect_checks_only_the_block_direction() {
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;
        use paint_artifact::CullRect;

        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new_with_cull(
            &context,
            CullRect::FromRect(crate::PaintRect {
                x: 0.0,
                y: 0.0,
                width: 20.0,
                height: 20.0,
            }),
            PaintPhase::kForeground,
        );
        let mut fragment = FragmentPaintData::default();
        fragment.kind = layout::result::FragmentKind::kLine;
        fragment.paint.ink_overflow = Some(FragmentPaintRect {
            offset: Offset::default(),
            size: Size {
                width: 10.0,
                height: 10.0,
            },
        });
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);

        node.paint_offset = Offset { x: 100.0, y: 5.0 };
        assert!(BoxFragmentPainter::ChildIntersectsCullRect(
            crate::paint_object::PaintObject::Fixture(&node),
            &paint_info
        ));
        node.paint_offset.y = 100.0;
        assert!(!BoxFragmentPainter::ChildIntersectsCullRect(
            crate::paint_object::PaintObject::Fixture(&node),
            &paint_info
        ));

        let mut vertical_fragment = fragment.clone();
        vertical_fragment.paint.writing_mode =
            paint_input_types::layout_input::WritingMode::kVerticalRl;
        let mut vertical_node = PaintTreeNode::default();
        vertical_node.SetOwnedFragmentForTesting(&vertical_fragment);
        vertical_node.paint_offset = Offset { x: 5.0, y: 100.0 };
        assert!(BoxFragmentPainter::ChildIntersectsCullRect(
            crate::paint_object::PaintObject::Fixture(&vertical_node),
            &paint_info
        ));
        vertical_node.paint_offset.x = 100.0;
        assert!(!BoxFragmentPainter::ChildIntersectsCullRect(
            crate::paint_object::PaintObject::Fixture(&vertical_node),
            &paint_info
        ));
    }

    #[test]
    fn forced_colors_backplates_split_paragraphs_and_exclude_atomic_inline_text() {
        fn text_fragment(x: f64, width: f64) -> (FragmentPaintData, f64) {
            let mut fragment = FragmentPaintData::default();
            fragment.kind = layout::result::FragmentKind::kText;
            fragment.size = Size {
                width,
                height: 10.0,
            };
            (fragment, x)
        }

        fn node<'a>(fragment: &'a FragmentPaintData, x: f64) -> Box<PaintTreeNode<'a>> {
            let mut node = PaintTreeNode::default();
            node.SetOwnedFragmentForTesting(fragment);
            node.paint_offset.x = x;
            Box::new(node)
        }

        let root_fragment = FragmentPaintData::default();
        let (first, first_x) = text_fragment(10.0, 5.0);
        let (mut break_one, break_one_x) = text_fragment(20.0, 0.0);
        break_one.paint.is_line_break = true;
        let (mut break_two, break_two_x) = text_fragment(21.0, 0.0);
        break_two.paint.is_line_break = true;
        let (second, second_x) = text_fragment(30.0, 5.0);
        let (mut one_break, one_break_x) = text_fragment(36.0, 0.0);
        one_break.paint.is_line_break = true;
        let (third, third_x) = text_fragment(40.0, 5.0);
        let atomic_fragment = {
            let mut fragment = FragmentPaintData::default();
            fragment.paint.painted_atomically = true;
            fragment
        };
        let (atomic_text, atomic_text_x) = text_fragment(100.0, 20.0);

        let mut root = PaintTreeNode::default();
        root.SetOwnedFragmentForTesting(&root_fragment);
        root.children.push(node(&first, first_x));
        root.children.push(node(&break_one, break_one_x));
        root.children.push(node(&break_two, break_two_x));
        root.children.push(node(&second, second_x));
        root.children.push(node(&one_break, one_break_x));
        root.children.push(node(&third, third_x));
        let mut atomic = node(&atomic_fragment, 100.0);
        atomic.children.push(node(&atomic_text, atomic_text_x));
        root.children.push(atomic);

        assert_eq!(
            BuildBackplates(crate::paint_object::PaintObject::Fixture(&root)),
            vec![
                crate::PaintRect {
                    x: 10.0,
                    y: 0.0,
                    width: 5.0,
                    height: 10.0,
                },
                crate::PaintRect {
                    x: 30.0,
                    y: 0.0,
                    width: 15.0,
                    height: 10.0,
                },
            ]
        );
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn forced_colors_backplate_records_the_exported_document_color() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintPhase, PaintRecording};

        let color = Color {
            red: 12.0 / 255.0,
            green: 34.0 / 255.0,
            blue: 56.0 / 255.0,
            alpha: 1.0,
        };
        let mut root_fragment = FragmentPaintData::default();
        root_fragment.paint.has_source = true;
        root_fragment.paint.is_inline_formatting_context = true;
        root_fragment.paint.in_forced_colors_mode = true;
        let (text, text_x) = {
            let mut fragment = FragmentPaintData::default();
            fragment.kind = layout::result::FragmentKind::kText;
            fragment.size = Size {
                width: 18.0,
                height: 9.0,
            };
            (fragment, 7.0)
        };
        let mut root = PaintTreeNode::default();
        root.SetOwnedFragmentForTesting(&root_fragment);
        let mut text_node = PaintTreeNode::default();
        text_node.SetOwnedFragmentForTesting(&text);
        text_node.paint_offset = Offset { x: text_x, y: 11.0 };
        root.children.push(Box::new(text_node));

        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new(&context, PaintPhase::kForcedColorsModeBackplate);
        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&root), &context).Paint(&paint_info);
        drop(paint_info);
        drop(context);

        let draws = recording
            .items
            .iter()
            .filter(|item| item.r#type == DisplayItemType::kDrawRect)
            .collect::<Vec<_>>();
        assert_eq!(draws.len(), 1);
        assert_eq!(draws[0].phase, PaintPhase::kForcedColorsModeBackplate);
        assert_eq!(draws[0].color, color);
        assert_eq!(
            draws[0].rect,
            crate::PaintRect {
                x: 7.0,
                y: 11.0,
                width: 18.0,
                height: 9.0,
            }
        );
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn root_group_records_the_opaque_base_backdrop_without_a_css_background() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintPhase, PaintRecording, PaintRect};
        use paint_artifact::display_item_id::DisplayItemIdType;

        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 320.0,
            height: 210.0,
        };
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_layout_view = true;
        fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            size: fragment.ViewSize(),
            ..FragmentPaintRect::default()
        });
        fragment.resources = Some(Arc::new(PaintResources {
            paints_opaque_base_background: true,
            ..PaintResources::default()
        }));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.is_root = true;
        let parent = node.contents_properties.nodes.transform.clone();
        node.contents_properties.nodes.transform =
            Arc::new(crate::paint_property_tree::TransformPaintPropertyNode {
                id: 41,
                parent: Some(parent),
                ..(*node.contents_properties.nodes.transform).clone()
            });

        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context)
            .PaintRootGroup(PaintPhase::kSelfBlockBackgroundOnly);
        drop(context);

        assert_eq!(recording.display_items.get(&crate::artifact_access::artifact_access()).len(), 1);
        assert_eq!(
            recording.display_items.get(&crate::artifact_access::artifact_access())[0].id.r#type,
            DisplayItemIdType::kDocumentRootBackdrop
        );
        assert_eq!(
            recording.display_items.get(&crate::artifact_access::artifact_access())[0].visual_rect,
            PaintRect {
                x: 0.0,
                y: 0.0,
                width: 320.0,
                height: 210.0,
            }
        );
        assert_eq!(recording.items.len(), 1);
        assert_eq!(recording.items[0].r#type, DisplayItemType::kDrawRect);
        assert_eq!(
            recording.items[0].phase,
            PaintPhase::kSelfBlockBackgroundOnly
        );
        assert_eq!(recording.items[0].color.alpha, 1.0);
        assert_eq!(recording.items[0].color.red, 1.0);
        assert!(recording.items[0].source_overwrite);
        assert_eq!(recording.chunks.get(&crate::artifact_access::artifact_access()).len(), 1);
        assert_eq!(
            recording.chunks.get(&crate::artifact_access::artifact_access())[0].id.r#type,
            DisplayItemIdType::kDocumentRootBackdrop
        );
        assert!(Arc::ptr_eq(
            &recording.chunks.get(&crate::artifact_access::artifact_access())[0].properties.transform,
            &node.contents_properties.nodes.transform,
        ));
        assert_eq!(
            recording.chunks.get(&crate::artifact_access::artifact_access())[0].bounds,
            recording.display_items.get(&crate::artifact_access::artifact_access())[0].visual_rect
        );
        assert_eq!(
            recording.chunks.get(&crate::artifact_access::artifact_access())[0].rect_known_to_be_opaque,
            recording.display_items.get(&crate::artifact_access::artifact_access())[0].visual_rect,
        );

        let mut skipped = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut skipped));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let mut paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            paint_info.SetSkipsBackground(true);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }
        assert!(skipped.items.is_empty());
        assert!(skipped.display_items.get(&crate::artifact_access::artifact_access()).is_empty());
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn layout_view_records_only_special_hit_test_data_over_its_source_background_rect() {
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;

        let mut fragment = FragmentPaintData::default();
        fragment.kind = FragmentKind::kBox;
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_layout_view = true;
        fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            size: fragment.ViewSize(),
            ..FragmentPaintRect::default()
        });
        fragment.paint.display_item_client_id = 91;
        fragment.paint.view_background_rect = Some(FragmentPaintRect {
            offset: Offset { x: 3.0, y: 4.0 },
            size: Size {
                width: 200.0,
                height: 120.0,
            },
        });
        fragment.resources = Some(Arc::new(PaintResources {
            paints_opaque_base_background: false,
            ..PaintResources::default()
        }));
        let mut node = PaintTreeNode::default();
        node.paint_offset = Offset { x: 10.0, y: 20.0 };
        node.is_root = true;
        node.SetOwnedFragmentForTesting(&fragment);

        let mut ordinary = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut ordinary));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }
        assert!(ordinary.chunks.get(&crate::artifact_access::artifact_access()).iter().all(|chunk| {
            chunk
                .compositor
                .as_deref()
                .and_then(|metadata| metadata.hit_test_data.as_deref())
                .is_none()
        }));

        node.fragment
            .as_mut()
            .unwrap()
            .paint
            .effective_allowed_touch_action = foundation::TouchAction::kPanX;
        node.fragment.as_mut().unwrap().paint.region_capture_crop_id = Some([17, 19]);
        let mut special = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut special));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }
        let access = crate::artifact_access::artifact_access();
        let hit = special
            .chunks.get(&access)
            .iter()
            .find_map(|chunk| {
                chunk
                    .compositor
                    .as_deref()
                    .and_then(|metadata| metadata.hit_test_data.as_deref())
            })
            .expect("LayoutView special hit-test metadata");
        let expected = PaintRect {
            x: 13.0,
            y: 24.0,
            width: 200.0,
            height: 120.0,
        };
        assert_eq!(
            hit.touch_action_rects,
            vec![(expected, foundation::TouchAction::kPanX.bits() as u32)]
        );
        let access = crate::artifact_access::artifact_access();
        let capture = special
            .chunks.get(&access)
            .iter()
            .find_map(|chunk| {
                chunk
                    .compositor
                    .as_deref()
                    .and_then(|metadata| metadata.region_capture_data.as_deref())
            })
            .expect("LayoutView region-capture metadata");
        assert_eq!(capture.as_slice(), &[([17, 19], expected)]);

        let fragment = node.fragment.as_mut().unwrap();
        fragment.paint.effective_allowed_touch_action = foundation::TouchAction::kAuto;
        fragment.paint.scroll_size = Size {
            width: 300.0,
            height: 180.0,
        };
        fragment.paint.scroll_container = Some(ScrollContainerPaintData {
            compositor_element_id: Default::default(),
            scrollable_axes: [true, true],
            scroll_origin: Offset::default(),
            scroll_position: Offset::default(),
            background_needs_repaint_on_scroll: None,
            prefers_non_composited_scrolling: None,
            scroll_snap_type: None,
            container_rect: FragmentPaintRect::default(),
            scrolling_background_visual_rect: FragmentPaintRect::default(),
            minimum_scroll_offset: Offset::default(),
            maximum_scroll_offset: Offset::default(),
            user_scrollable_horizontal: true,
            user_scrollable_vertical: true,
            scrolling_background_client_id: 177,
            scrolling_background_client_invalidation_reason: None,
            scrolling_background_client_is_cacheable: true,
            scrolling_background_client_is_just_created: std::cell::Cell::new(false),
        });
        let mut contents = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut contents));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let mut paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            paint_info.SetIsPaintingBackgroundInContentsSpace(true);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }
        let expected_contents = PaintRect {
            x: 10.0,
            y: 20.0,
            width: 300.0,
            height: 180.0,
        };
        let access = crate::artifact_access::artifact_access();
        let contents_chunk = contents
            .chunks.get(&access)
            .iter()
            .find(|chunk| chunk.id.client_id == 177)
            .expect("scrolling-background metadata client");
        assert_eq!(contents_chunk.bounds, expected_contents);
        let contents_capture = contents_chunk
            .compositor
            .as_deref()
            .and_then(|metadata| metadata.region_capture_data.as_deref())
            .expect("scrolling-background region-capture metadata");
        assert_eq!(
            contents_capture.as_slice(),
            &[([17, 19], expected_contents)]
        );
    }

    #[test]
    fn scroll_hit_test_metadata_respects_omit_compositing_and_canvas_exception() {
        assert!(ShouldRecordScrollHitTestDataForPaint(false, false, false));
        assert!(!ShouldRecordScrollHitTestDataForPaint(true, false, false));
        assert!(!ShouldRecordScrollHitTestDataForPaint(true, true, false));
        assert!(!ShouldRecordScrollHitTestDataForPaint(true, false, true));
        assert!(ShouldRecordScrollHitTestDataForPaint(true, true, true));
    }

    #[test]
    fn missing_image_placeholder_uses_layout_image_identity_and_half_pixel_inset() {
        let content = crate::PaintRect {
            x: 10.2,
            y: 20.2,
            width: 30.4,
            height: 40.4,
        };
        let snapped = crate::PaintRect {
            x: 10.0,
            y: 20.0,
            width: 31.0,
            height: 41.0,
        };
        assert_eq!(
            MissingImagePlaceholderRect(true, content, snapped),
            Some(crate::PaintRect {
                x: 10.5,
                y: 20.5,
                width: 30.0,
                height: 40.0,
            })
        );
        assert_eq!(MissingImagePlaceholderRect(false, content, snapped), None);
        assert_eq!(
            MissingImagePlaceholderRect(
                true,
                crate::PaintRect {
                    width: 2.0,
                    ..content
                },
                snapped,
            ),
            None
        );
    }

    #[test]
    fn svg_sprite_visual_rect_uses_only_a_fully_contained_local_cull_rect() {
        use image_resource::{
            ContainerKey, DocumentPaintContent, DocumentPaintRecord, PaintImageContent,
        };
        use paint_input_types::layout_input::PaintImage;

        let record: Arc<dyn DocumentPaintRecord> = Arc::new(0u8);
        let svg = PaintImage {
            content: PaintImageContent::Document(Arc::new(DocumentPaintContent::new(
                ContainerKey::default(),
                record,
            ))),
            ..Default::default()
        };
        let bitmap = PaintImage {
            content: PaintImageContent::bitmap(Vec::new()),
            ..Default::default()
        };
        let visual = crate::PaintRect {
            x: 10.25,
            y: 20.25,
            width: 100.0,
            height: 80.0,
        };
        let local_cull = crate::PaintRect {
            x: 30.0,
            y: 40.0,
            width: 20.0,
            height: 10.0,
        };
        assert_eq!(
            SvgSpriteVisualRect(&svg, visual, Some(local_cull)),
            crate::PaintRect {
                x: 30.0,
                y: 40.0,
                width: 20.0,
                height: 10.0,
            }
        );
        assert_eq!(
            SvgSpriteVisualRect(&bitmap, visual, Some(local_cull)),
            visual
        );

        let partially_outside = crate::PaintRect {
            x: 100.0,
            y: 60.0,
            width: 20.0,
            height: 20.0,
        };
        assert_eq!(
            SvgSpriteVisualRect(&svg, visual, Some(partially_outside)),
            visual
        );
    }

    #[test]
    fn replaced_image_availability_rejects_null_or_malformed_frames() {
        use image_resource::PaintImageContent;
        use paint_input_types::layout_input::PaintImage;

        assert!(!IsPaintImageAvailable(&PaintImage::default()));
        assert!(!IsPaintImageAvailable(&PaintImage {
            width: 1,
            height: 1,
            content: PaintImageContent::bitmap(vec![0; 3]),
            ..Default::default()
        }));
        assert!(IsPaintImageAvailable(&PaintImage {
            width: 1,
            height: 1,
            content: PaintImageContent::bitmap(vec![0; 4]),
            ..Default::default()
        }));
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn forced_dark_replaced_icon_reaches_the_raster_image_flag() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintPhase, PaintRecording};
        use image_resource::{PaintImage, PaintImageContent};

        let mut fragment = FragmentPaintData::default();
        fragment.content_size = Size {
            width: 128.0,
            height: 128.0,
        };
        fragment.paint.replaced_is_image = true;
        fragment.paint.replaced_content = Some(ReplacedContentPaintData {
            size: fragment.ViewContentSize(),
            is_image: true,
            ..Default::default()
        });
        fragment.resources = Some(Arc::new(PaintResources {
            images: vec![PaintImage {
                id: 7,
                width: 100,
                height: 100,
                content: PaintImageContent::bitmap(vec![0; 100 * 100 * 4]),
                ..Default::default()
            }].into(),
            // 128 layout pixels become the 64 CSS-pixel icon threshold.
            layout_zoom_factor: 2.0,
            ..Default::default()
        }));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);

        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);

        drop(paint_info);
        drop(context);
        let image = recording
            .items
            .iter()
            .find(|item| item.r#type == DisplayItemType::kDrawImageRect)
            .expect("replaced image draw");
        assert!(image.use_dark_mode_for_image);
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn layout_image_paint_entry_is_recorded_even_without_an_image_drawing() {
        use crate::paint_context::PaintContext;
        use crate::{PaintPhase, PaintRecording};

        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.replaced_is_image = true;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);

        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);

        drop(paint_info);
        drop(context);
        assert_eq!(
            recording
                .PaintedLayoutImageResourceIds()
                .collect::<Vec<_>>(),
            vec![7]
        );
        assert!(recording.items.is_empty());
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn unavailable_layout_image_resource_paints_the_missing_image_placeholder() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintPhase, PaintRecording};
        use image_resource::{PaintImage, PaintImageContent};

        let mut fragment = FragmentPaintData::default();
        fragment.content_size = Size {
            width: 30.0,
            height: 40.0,
        };
        fragment.paint.replaced_is_image = true;
        fragment.paint.replaced_content = Some(ReplacedContentPaintData {
            size: fragment.ViewContentSize(),
            is_image: true,
            ..Default::default()
        });
        fragment.resources = Some(Arc::new(PaintResources {
            fonts: Default::default(),
            font_outlines: None,
            images: vec![PaintImage {
                id: 7,
                width: 1,
                height: 1,
                content: PaintImageContent::bitmap(vec![0; 3]),
                ..Default::default()
            }].into(),
            canvases: Default::default(),
            device_pixel_ratio: 1.0,
            preferred_color_scheme: 0,
            layout_zoom_factor: 1.0,
            base_background_color: Color::default(),
            paints_opaque_base_background: false,
            should_clear_document_background: true,
            viewport: None,
        }));
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());

        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);
        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);

        drop(context);
        let placeholder = recording
            .items
            .iter()
            .find(|item| item.r#type == DisplayItemType::kStrokeRect)
            .expect("missing image placeholder");
        assert!(placeholder.color.red < 211.0 / 255.0);
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn unavailable_layout_image_skips_placeholder_for_selection_drag_image() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintPhase, PaintRecording};

        let mut fragment = FragmentPaintData::default();
        fragment.content_size = Size {
            width: 30.0,
            height: 40.0,
        };
        fragment.paint.replaced_is_image = true;
        fragment.paint.replaced_content = Some(ReplacedContentPaintData {
            size: fragment.ViewContentSize(),
            is_image: true,
            ..Default::default()
        });
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new(&context, PaintPhase::kSelectionDragImage);

        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);

        drop(paint_info);
        drop(context);
        assert!(!recording
            .items
            .iter()
            .any(|item| item.r#type == DisplayItemType::kStrokeRect));
        assert!(fragment.paint.image_last_paint_rect.get().is_none());
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn selection_drag_image_routes_only_selected_replaced_content() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintPhase, PaintRecording};
        use image_resource::{PaintImage, PaintImageContent};

        for (selection_state, should_draw) in [
            (SelectionState::kNone, false),
            (SelectionState::kStartAndEnd, true),
        ] {
            let mut fragment = FragmentPaintData::default();
            fragment.content_size = Size {
                width: 30.0,
                height: 40.0,
            };
            fragment.paint.has_source = true;
            fragment.paint.establishes_paint_state = true;
            fragment.paint.source_kind = NodeKind::kReplaced;
            fragment.paint.replaced_is_image = true;
            fragment.paint.replaced_selection_state = selection_state;
            fragment.paint.replaced_content = Some(ReplacedContentPaintData {
                size: fragment.ViewContentSize(),
                is_image: true,
                ..Default::default()
            });
            fragment.resources = Some(Arc::new(PaintResources {
                fonts: Default::default(),
                font_outlines: None,
                images: vec![PaintImage {
                    id: 7,
                    width: 1,
                    height: 1,
                    content: PaintImageContent::bitmap(vec![0, 0, 0, 255]),
                    ..Default::default()
                }].into(),
                canvases: Default::default(),
                device_pixel_ratio: 1.0,
                preferred_color_scheme: 0,
                layout_zoom_factor: 1.0,
                base_background_color: Color::default(),
                paints_opaque_base_background: false,
                should_clear_document_background: true,
                viewport: None,
            }));
            let mut node = PaintTreeNode::default();
            node.SetOwnedFragmentForTesting(&fragment);
            let mut recording = PaintRecording::default();
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelectionDragImage);

            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).Paint(&paint_info);

            drop(context);
            assert_eq!(
                recording
                    .items
                    .iter()
                    .any(|item| item.r#type == DisplayItemType::kDrawImageRect),
                should_draw,
                "selection_state={selection_state:?}"
            );
        }
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn selected_replaced_leaf_paints_exported_selection_rect_after_contents() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintPhase, PaintRecording};

        let selection_color = Color {
            red: 0.1,
            green: 0.2,
            blue: 0.3,
            alpha: 0.75,
        };
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.establishes_paint_state = true;
        fragment.paint.source_kind = NodeKind::kReplaced;
        fragment.paint.replaced_selection_state = SelectionState::kStartAndEnd;
        fragment.paint.replaced_local_selection_visual_rect = Some(FragmentPaintRect {
            offset: Offset { x: 2.0, y: 3.0 },
            size: Size {
                width: 10.0,
                height: 20.0,
            },
        });
        fragment.pre_paint_invalidation.can_be_selection_leaf = true;
        let mut node = PaintTreeNode::default();
        node.paint_offset = Offset { x: 5.0, y: 7.0 };
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);

        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintAfterChildren(&paint_info);

        drop(context);
        let tint = recording
            .items
            .iter()
            .find(|item| item.r#type == DisplayItemType::kDrawRect)
            .expect("selection tint");
        assert_eq!(
            tint.rect,
            PaintRect {
                x: 7.0,
                y: 10.0,
                width: 10.0,
                height: 20.0,
            }
        );
        assert_eq!(tint.color, selection_color);
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn privacy_preserving_layout_image_paint_requires_same_origin_pixels() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintPhase, PaintRecording};
        use image_resource::{PaintImage, PaintImageContent};
        use paint_artifact::paint_flags::PaintFlag;

        for (is_cors_same_origin, should_draw) in [(false, false), (true, true)] {
            let mut fragment = FragmentPaintData::default();
            fragment.content_size = Size {
                width: 30.0,
                height: 40.0,
            };
            fragment.paint.replaced_is_image = true;
            fragment.paint.replaced_content = Some(ReplacedContentPaintData {
                size: fragment.ViewContentSize(),
                is_image: true,
                ..Default::default()
            });
            fragment.resources = Some(Arc::new(PaintResources {
                fonts: Default::default(),
                font_outlines: None,
                images: vec![PaintImage {
                    id: 7,
                    width: 1,
                    height: 1,
                    is_cors_same_origin,
                    content: PaintImageContent::bitmap(vec![0, 0, 0, 255]),
                    ..Default::default()
                }].into(),
                canvases: Default::default(),
                device_pixel_ratio: 1.0,
                preferred_color_scheme: 0,
                layout_zoom_factor: 1.0,
                base_background_color: Color::default(),
                paints_opaque_base_background: false,
                should_clear_document_background: true,
                viewport: None,
            }));
            let mut node = PaintTreeNode::default();
            node.SetOwnedFragmentForTesting(&fragment);
            let mut recording = PaintRecording::default();
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new_with_flags(
                &context,
                PaintPhase::kForeground,
                false,
                PaintFlag::kPrivacyPreserving,
            );

            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);

            drop(paint_info);
            drop(context);
            assert_eq!(
                recording
                    .items
                    .iter()
                    .any(|item| item.r#type == DisplayItemType::kDrawImageRect),
                should_draw,
                "same_origin={is_cors_same_origin}"
            );
            assert_eq!(
                fragment.paint.image_last_paint_rect.get().is_some(),
                should_draw,
                "same_origin={is_cors_same_origin}"
            );
        }
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn under_invalidation_diagnostic_marks_only_animated_layout_image_uncacheable() {
        use crate::paint_context::PaintContext;
        use crate::{PaintPhase, PaintRecording};
        use image_resource::{
            PaintImage, PaintImageAnimationInfo, PaintImageAnimationMetadata,
            PaintImageAnimationType, PaintImageCompletionState, PaintImageContent,
            PaintImageMetadata,
        };

        for (animation_type, should_cache) in [
            (PaintImageAnimationType::Static, true),
            (PaintImageAnimationType::Animated, false),
        ] {
            let mut fragment = FragmentPaintData::default();
            fragment.content_size = Size {
                width: 30.0,
                height: 40.0,
            };
            fragment.paint.replaced_is_image = true;
            fragment.paint.display_item_client_is_cacheable = true;
            fragment.paint.display_item_client_invalidation_reason =
                Some(foundation::PaintInvalidationReason::kNone);
            fragment.paint.replaced_content = Some(ReplacedContentPaintData {
                size: fragment.ViewContentSize(),
                is_image: true,
                ..Default::default()
            });
            fragment.resources = Some(Arc::new(PaintResources {
                fonts: Default::default(),
                font_outlines: None,
                images: vec![PaintImage {
                    id: 7,
                    width: 1,
                    height: 1,
                    compositor_metadata: Ok(PaintImageMetadata {
                        animation: PaintImageAnimationMetadata::Known(PaintImageAnimationInfo {
                            animation_type,
                            repetition_count: 0,
                            frame_count: if animation_type == PaintImageAnimationType::Animated {
                                2
                            } else {
                                1
                            },
                        }),
                        completion_state: PaintImageCompletionState::Done,
                        is_multipart: false,
                    }),
                    content: PaintImageContent::bitmap(vec![0, 0, 0, 255]),
                    ..Default::default()
                }].into(),
                canvases: Default::default(),
                device_pixel_ratio: 1.0,
                preferred_color_scheme: 0,
                layout_zoom_factor: 1.0,
                base_background_color: Color::default(),
                paints_opaque_base_background: false,
                should_clear_document_background: true,
                viewport: None,
            }));
            let mut node = PaintTreeNode::default();
            node.SetOwnedFragmentForTesting(&fragment);
            let mut recording = PaintRecording::default();
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            context
                .borrow_mut()
                .SetPaintUnderInvalidationCheckingForTesting(true);
            let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);

            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);

            drop(paint_info);
            drop(context);
            assert_eq!(recording.display_items.get(&crate::artifact_access::artifact_access()).len(), 1);
            assert_eq!(recording.display_items.get(&crate::artifact_access::artifact_access())[0].is_cacheable, should_cache);
            assert_eq!(
                recording.display_items.get(&crate::artifact_access::artifact_access())[0].paint_invalidation_reason,
                Some(if should_cache {
                    foundation::PaintInvalidationReason::kNone
                } else {
                    foundation::PaintInvalidationReason::kUncacheable
                })
            );
        }
    }

    #[test]
    fn layout_image_decoding_mode_tracks_content_transitions_and_explicit_preference() {
        let fragment = FragmentPaintData::default();
        let image_1 = PaintImage {
            paint_image_id: image_resource::PaintImageId(1),
            ..Default::default()
        };
        let image_2 = PaintImage {
            paint_image_id: image_resource::PaintImageId(2),
            ..Default::default()
        };
        assert_eq!(
            ImageDecodingModeForPainting(&fragment, &image_1),
            image_resource::ImageDecodingMode::kUnspecified
        );
        assert_eq!(
            ImageDecodingModeForPainting(&fragment, &image_2),
            image_resource::ImageDecodingMode::kSync,
            "an unspecified content transition is forced synchronous"
        );

        let mut explicit = FragmentPaintData::default();
        explicit.paint.image_decoding_mode = image_resource::ImageDecodingMode::kAsync;
        assert_eq!(
            ImageDecodingModeForPainting(&explicit, &image_1),
            image_resource::ImageDecodingMode::kAsync
        );
        assert_eq!(
            ImageDecodingModeForPainting(&explicit, &image_2),
            image_resource::ImageDecodingMode::kAsync,
            "an authored async preference wins across a content transition"
        );
    }

    #[test]
    fn image_painted_rect_invalidates_only_when_the_retained_value_changes() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.replaced_is_image = true;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let first = crate::PaintRect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
        };
        assert!(UpdateImagePaintedRect(crate::paint_object::PaintObject::Fixture(&node), first));
        assert_eq!(
            fragment.paint.image_last_paint_rect.get(),
            Some(FragmentPaintRect {
                offset: Offset { x: 10.0, y: 20.0 },
                size: Size {
                    width: 30.0,
                    height: 40.0,
                },
            })
        );
        assert!(!UpdateImagePaintedRect(crate::paint_object::PaintObject::Fixture(&node), first));
        assert!(UpdateImagePaintedRect(
            crate::paint_object::PaintObject::Fixture(&node),
            crate::PaintRect {
                width: 20.0,
                ..first
            }
        ));
    }

    #[test]
    fn display_lock_blocks_layout_image_content_before_recording() {
        use crate::paint_context::PaintContext;
        use crate::{PaintPhase, PaintRecording};

        let mut fragment = FragmentPaintData::default();
        fragment.paint.replaced_is_image = true;
        fragment.paint.child_paint_blocked_by_display_lock = true;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());

        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);
        BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintReplaced(&paint_info);

        drop(context);
        assert!(recording.display_items.get(&crate::artifact_access::artifact_access()).is_empty());
        assert!(recording.items.is_empty());
        assert_eq!(fragment.paint.image_last_paint_rect.get(), None);
    }

    #[test]
    fn image_drawing_cache_reuses_only_an_unchanged_painted_rect() {
        use crate::display_item_id::{DisplayItemId, DisplayItemIdType};
        use crate::paint_context::PaintContext;
        use crate::{
            DisplayItem, PaintPhase, PaintRecording, RasterEffectOutset, RecordedDisplayItem,
            RecordedDisplayItemKind,
        };

        let mut fragment = FragmentPaintData::default();
        fragment.paint.display_item_client_id = 9;
        fragment.paint.display_item_client_is_cacheable = true;
        fragment.paint.display_item_client_invalidation_reason =
            Some(foundation::PaintInvalidationReason::kNone);
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let id = DisplayItemId {
            client_id: 9,
            r#type: DisplayItemIdType::PaintPhaseToDrawingType(PaintPhase::kForeground),
            fragment: 0,
        };
        let visual_rect = crate::PaintRect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
        };
        let mut previous = PaintRecording::default();
        previous.items = Arc::new(vec![DisplayItem {
            rect: visual_rect,
            ..Default::default()
        }].into());
        previous.display_items.make_mut().push(RecordedDisplayItem {
            is_cacheable: true,
            is_tombstone: false,
            paint_invalidation_reason: Some(foundation::PaintInvalidationReason::kNone),
            scrollbar: None,
            foreign_layer: None,
            kind: RecordedDisplayItemKind::Drawing,
            id,
            visual_rect,
            visual_rect_is_accurate: true,
            draws_content: true,
            raster_effect_outset: RasterEffectOutset::kNone,
            record_rect_known_to_be_opaque: Default::default(),
            record_background: Default::default(),
            record_has_text: false,
            record_begin: 0,
            record_end: 1,
            record_source: None,
            scroll_translation: None,
        });
        let previous = Arc::new(previous);

        let mut reused = PaintRecording::default();
        let context = RefCell::new(PaintContext::WithEditingAndCache(
            &mut reused,
            Default::default(),
            Some(Arc::clone(&previous)),
        ));
        assert!(UseCachedImageDrawingIfPossible(
            &context,
            crate::paint_object::PaintObject::Fixture(&node),
            PaintPhase::kForeground,
            false,
        ));
        drop(context);
        assert_eq!(reused.display_items.get(&crate::artifact_access::artifact_access()).len(), 1);

        let mut changed = PaintRecording::default();
        let context = RefCell::new(PaintContext::WithEditingAndCache(
            &mut changed,
            Default::default(),
            Some(previous),
        ));
        assert!(!UseCachedImageDrawingIfPossible(
            &context,
            crate::paint_object::PaintObject::Fixture(&node),
            PaintPhase::kForeground,
            true,
        ));
        drop(context);
        assert!(changed.display_items.get(&crate::artifact_access::artifact_access()).is_empty());
    }

    #[test]
    fn table_parts_do_not_record_scroll_hit_test_data() {
        use layout::values::Display;

        assert!(!ShouldRecordHitTestData(Display::kTableRow));
        assert!(!ShouldRecordHitTestData(Display::kTableSection));
        assert!(!ShouldRecordHitTestData(Display::kTableHeaderGroup));
        assert!(!ShouldRecordHitTestData(Display::kTableFooterGroup));
        assert!(ShouldRecordHitTestData(Display::kBlock));
    }

    #[test]
    fn hit_test_opaqueness_uses_source_visibility_and_svg_child_identity() {
        use crate::paint_engine::PaintHitTestOpaqueness;

        let mut fragment = FragmentPaintData::default();
        assert_eq!(
            GetHitTestOpaqueness(&fragment),
            PaintHitTestOpaqueness::Opaque
        );

        fragment.paint.source_kind = NodeKind::kSvgShape;
        fragment.paint.is_svg_child = true;
        assert_eq!(
            GetHitTestOpaqueness(&fragment),
            PaintHitTestOpaqueness::Mixed
        );

        fragment.paint.source_kind = NodeKind::kSvgGroup;
        fragment.paint.is_svg_child = false;
        assert_eq!(
            GetHitTestOpaqueness(&fragment),
            PaintHitTestOpaqueness::Opaque
        );

        fragment.paint.visible_to_hit_testing = false;
        assert_eq!(
            GetHitTestOpaqueness(&fragment),
            PaintHitTestOpaqueness::Transparent
        );
    }

    #[test]
    fn ordinary_outline_is_deferred_but_self_outline_is_direct() {
        use crate::PaintPhase;

        assert!(PaintsSelfOutlineAfterChildren(PaintPhase::kOutline));
        assert!(!PaintsSelfOutlineBeforeChildren(PaintPhase::kOutline));
        assert!(PaintsSelfOutlineBeforeChildren(
            PaintPhase::kSelfOutlineOnly,
        ));
        assert!(!PaintsSelfOutlineAfterChildren(
            PaintPhase::kSelfOutlineOnly,
        ));
        assert!(!PaintsSelfOutlineBeforeChildren(
            PaintPhase::kDescendantOutlinesOnly,
        ));
        assert!(!PaintsSelfOutlineAfterChildren(
            PaintPhase::kDescendantOutlinesOnly,
        ));
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn exact_single_outline_rect_and_metrics_drive_recording() {
        use crate::paint_context::PaintContext;
        use crate::paint_engine::DisplayItemType;
        use crate::{PaintPhase, PaintRecording, PaintRect};
        use layout::result::SelfOutlinePaintData;
        use paint_input_types::FragmentPaintRect;
        use paint_input_types::layout_input::{BorderLineStyle, Offset, Size};
        use paint_input_types::layout_input_types::Color;

        let mut fragment = FragmentPaintData::default();
        fragment.node_id = 7;
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            size: fragment.ViewSize(),
            ..FragmentPaintRect::default()
        });
        fragment.paint.self_outline = Some(SelfOutlinePaintData {
            rects: vec![FragmentPaintRect {
                offset: Offset { x: 10.0, y: 20.0 },
                size: Size {
                    width: 30.0,
                    height: 40.0,
                },
            }],
            width: 6.0,
            offset: 2.0,
        });

        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 100.0, y: 200.0 };
        let mut output = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut output));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintOutline(PaintPhase::kSelfOutlineOnly);
            context.borrow_mut().Finish();
        }

        let outline = output
            .items
            .iter()
            .find(|item| item.r#type == DisplayItemType::kStrokeRect)
            .expect("exact outline should record a stroke");
        assert_eq!(
            outline.rect,
            PaintRect {
                x: 105.0,
                y: 215.0,
                width: 40.0,
                height: 50.0,
            }
        );
        assert_eq!(outline.stroke_width, 6.0);
        assert!((outline.color.red - 18.0 / 255.0).abs() < 0.00001);
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn fieldset_mask_dispatch_uses_the_legend_contracted_reference_rect() {
        use crate::display_item_id::DisplayItemIdType;
        use crate::paint_context::PaintContext;
        use crate::PaintRecording;
        use layout::result::FieldsetPaintData;
        use paint_input_types::paint_input::NinePieceImagePaint;

        let mut fragment = FragmentPaintData::default();
        fragment.node_id = 17;
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        fragment.paint.fieldset = Some(Arc::new(FieldsetPaintData {
            border_outsets: Edges {
                top: 7.0,
                right: 4.0,
                bottom: 3.0,
                left: 6.0,
            },
            ..FieldsetPaintData::default()
        }));

        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 20.0, y: 30.0 };
        node.applies_mask = true;
        let mut output = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut output));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintMask(
                DisplayItemIdType::PaintPhaseToDrawingType(PaintPhase::kMask),
            );
            context.borrow_mut().Finish();
        }

        assert_eq!(output.display_items.get(&crate::artifact_access::artifact_access()).len(), 1);
        assert_eq!(
            output.display_items.get(&crate::artifact_access::artifact_access())[0].visual_rect,
            PaintRect {
                x: 21.0,
                y: 35.0,
                width: 98.0,
                height: 76.0,
            }
        );
        assert!(!output.display_items.get(&crate::artifact_access::artifact_access())[0].draws_content);
    }

    #[test]
    fn text_combine_caret_is_always_unscaled_before_children() {
        use paint_input_types::CaretShape;

        for shape in [
            CaretShape::kBar,
            CaretShape::kBlock,
            CaretShape::kUnderscore,
        ] {
            assert!(PaintsCaretBeforeChildren(Some(shape), true));
            assert!(!PaintsCaretAfterChildren(Some(shape), true));
        }
        assert!(PaintsCaretBeforeChildren(Some(CaretShape::kBlock), false));
        assert!(PaintsCaretAfterChildren(Some(CaretShape::kBar), false));
        assert!(PaintsCaretAfterChildren(
            Some(CaretShape::kUnderscore),
            false,
        ));
        assert!(!PaintsCaretAfterChildren(None, false));
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn text_combine_parent_paint_follows_children_and_the_restored_transform() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItem, DisplayItemType, PaintPhase, PaintRecording};

        let mut fragment = FragmentPaintData::default();
        fragment.paint.establishes_paint_state = true;
        fragment.paint.is_printing = true;
        fragment.paint.text_combine = Some(TextCombinePaintData {
            emphasis: Some(TextCombineEmphasisPaintData {
                glyph_runs: vec![Default::default()],
                color: Color {
                    red: 1.0,
                    green: 1.0,
                    blue: 1.0,
                    alpha: 1.0,
                },
                ..TextCombineEmphasisPaintData::default()
            }),
            ..Default::default()
        });
        fragment.size = Size {
            width: 20.0,
            height: 16.0,
        };
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.applies_transform = true;

        let mut recording = PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut recording));
        context.borrow_mut().BindPainterRegistry(crate::TestPainters());
        let paint_info = PaintInfo::new(&context, PaintPhase::kForeground);

        let painter = BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context);
        painter.Paint(&paint_info);
        context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kClipRect,
                phase: PaintPhase::kForeground,
                ..Default::default()
            },
            crate::paint_object::PaintObject::Fixture(&node),
        );
        painter.PaintAfterChildren(&paint_info);
        drop(context);

        let types: Vec<_> = recording.items.iter().map(|item| item.r#type).collect();
        assert_eq!(
            types,
            vec![
                DisplayItemType::kClipRect,
                DisplayItemType::kDrawGlyphRun,
            ]
        );
        let emphasis = recording.items.last().expect("emphasis item");
        assert_eq!(emphasis.color.red, 171.0 / 255.0);
        assert_eq!(emphasis.color.green, 171.0 / 255.0);
        assert_eq!(emphasis.color.blue, 171.0 / 255.0);
    }

    #[test]
    fn fixed_and_local_backgrounds_use_viewport_zoom_and_scroll_geometry() {
        let mut fixed_fragment = FragmentPaintData::default();
        fixed_fragment.resources = Some(Arc::new(PaintResources {
            layout_zoom_factor: 1.5,
            viewport: Some(ViewportGeometry {
                size: IntSize {
                    width: 320,
                    height: 200,
                },
                ..ViewportGeometry::default()
            }),
            ..PaintResources::default()
        }));
        let mut fixed = PaintTreeNode::default();
        fixed.SetOwnedFragmentForTesting(&fixed_fragment);
        // The fixture paints in the root transform space, which is its own
        // frame viewport space: the viewport origin maps to itself.
        let viewport = FixedBackgroundPositioningArea(crate::paint_object::PaintObject::Fixture(&fixed)).unwrap();
        assert_eq!((viewport.x, viewport.y), (0.0, 0.0));
        assert_eq!((viewport.width, viewport.height), (480.0, 300.0));

        let mut local_fragment = FragmentPaintData::default();
        local_fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        local_fragment.paint.scroll_offset = Offset { x: 13.75, y: 17.25 };
        local_fragment.paint.pixel_snapped_scrolled_content_offset = Offset { x: 13.0, y: 17.0 };
        local_fragment.paint.scroll_size = Size {
            width: 240.0,
            height: 180.0,
        };
        local_fragment.paint.border.left = 2.0;
        local_fragment.paint.border.right = 3.0;
        local_fragment.paint.border.top = 4.0;
        local_fragment.paint.border.bottom = 5.0;
        local_fragment.paint.padding.left = 6.0;
        local_fragment.paint.padding.right = 7.0;
        local_fragment.paint.padding.top = 8.0;
        local_fragment.paint.padding.bottom = 9.0;
        local_fragment.paint.scroll_container = Some(ScrollContainerPaintData {
            compositor_element_id: Default::default(),
            scrollable_axes: [true, true],
            scroll_origin: Offset::default(),
            scroll_position: local_fragment.paint.ScrollOffset(),
            background_needs_repaint_on_scroll: None,
            prefers_non_composited_scrolling: None,
            scroll_snap_type: None,
            container_rect: FragmentPaintRect::default(),
            scrolling_background_visual_rect: FragmentPaintRect {
                offset: Offset { x: 3.0, y: 5.0 },
                size: Size {
                    width: 97.0,
                    height: 71.0,
                },
            },
            minimum_scroll_offset: Offset::default(),
            maximum_scroll_offset: Offset::default(),
            user_scrollable_horizontal: true,
            user_scrollable_vertical: true,
            scrolling_background_client_id: 0,
            scrolling_background_client_invalidation_reason: None,
            scrolling_background_client_is_cacheable: true,
            scrolling_background_client_is_just_created: std::cell::Cell::new(false),
        });
        let mut local = PaintTreeNode::default();
        local.SetOwnedFragmentForTesting(&local_fragment);
        local.paint_offset = Offset { x: 50.0, y: 40.0 };
        let contents = LocalBackgroundBorderRect(crate::paint_object::PaintObject::Fixture(&local), None, crate::TestPainters());
        assert_eq!((contents.x, contents.y), (37.0, 23.0));
        assert_eq!((contents.width, contents.height), (245.0, 189.0));
        let visual = ScrollingBackgroundVisualRect(crate::paint_object::PaintObject::Fixture(&local), None);
        assert_eq!((visual.x, visual.y), (53.0, 45.0));
        assert_eq!((visual.width, visual.height), (97.0, 71.0));
        let content_clip = BackgroundBoxRectWithin(crate::paint_object::PaintObject::Fixture(&local), BackgroundBox::kContentBox, contents);
        assert_eq!((content_clip.x, content_clip.y), (45.0, 35.0));
        assert_eq!((content_clip.width, content_clip.height), (227.0, 163.0));
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn canvas_background_images_use_document_element_positioning_geometry() {
        use crate::paint_context::PaintContext;
        use crate::{DisplayItemType, PaintRecording};

        let canvas_color = Color {
            red: 0.25,
            green: 0.5,
            blue: 0.75,
            alpha: 1.0,
        };
        let mut fragment = FragmentPaintData::default();
        fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        fragment.resources = Some(Arc::new(PaintResources {
            paints_opaque_base_background: true,
            ..PaintResources::default()
        }));
        let mut node = PaintTreeNode::default();
        node.paint_offset = Offset { x: 100.0, y: 200.0 };
        node.SetOwnedFragmentForTesting(&fragment);

        assert_eq!(
            CanvasBackgroundPositioningBoxRect(crate::paint_object::PaintObject::Fixture(&node), None, crate::TestPainters(), BackgroundBox::kBorderBox),
            PaintRect {
                x: 25.0,
                y: 30.0,
                width: 300.0,
                height: 200.0,
            }
        );
        assert_eq!(
            CanvasBackgroundPositioningBoxRect(crate::paint_object::PaintObject::Fixture(&node), None, crate::TestPainters(), BackgroundBox::kPaddingBox),
            PaintRect {
                x: 30.0,
                y: 32.0,
                width: 292.0,
                height: 194.0,
            }
        );
        assert_eq!(
            CanvasBackgroundPositioningBoxRect(crate::paint_object::PaintObject::Fixture(&node), None, crate::TestPainters(), BackgroundBox::kContentBox),
            PaintRect {
                x: 39.0,
                y: 38.0,
                width: 276.0,
                height: 180.0,
            }
        );

        let mut recording = PaintRecording::default();
        {
            let context = RefCell::new(PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintCanvasBackground(&paint_info);
            context.borrow_mut().Finish();
        }
        assert!(recording.first_painted);
        assert!(recording
            .items
            .iter()
            .any(|item| item.r#type == DisplayItemType::kDrawRect && item.color == canvas_color));

        let mut ignored = PaintRecording::default();
        {
            let _scope = crate::ignore_paint_timing_scope::IgnorePaintTimingScope::new();
            crate::ignore_paint_timing_scope::IgnorePaintTimingScope::IncrementIgnoreDepth();
            let context = RefCell::new(PaintContext::new(&mut ignored));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&node), &context).PaintCanvasBackground(&paint_info);
            context.borrow_mut().Finish();
        }
        assert!(!ignored.first_painted);
    }

    #[test]
    #[ignore = "TODO(LC2): hand-built fixture has no live ComputedStyle"]
    fn canvas_background_uses_document_element_pre_transform_state() {
        use crate::paint_property_tree::{PaintPropertyNodeLifecycle, TransformPaintPropertyNode};

        let mut root_fragment = FragmentPaintData::default();
        root_fragment.node_id = 1;
        root_fragment.size = Size {
            width: 100.0,
            height: 80.0,
        };
        root_fragment.paint.has_source = true;
        root_fragment.paint.establishes_paint_state = true;
        root_fragment.paint.is_layout_view = true;
        root_fragment.paint.background_transfers_to_view = true;
        root_fragment.paint.box_self_visual_overflow = Some(FragmentPaintRect {
            size: root_fragment.size,
            ..FragmentPaintRect::default()
        });
        root_fragment.resources = Some(Arc::new(PaintResources {
            paints_opaque_base_background: true,
            ..PaintResources::default()
        }));

        let mut root = PaintTreeNode::default();
        root.SetOwnedFragmentForTesting(&root_fragment);
        let view_contents_transform = root.contents_properties.nodes.transform.clone();
        let document_pre_transform = Arc::new(TransformPaintPropertyNode {
            lifecycle: PaintPropertyNodeLifecycle::default(),
            id: 91,
            parent: Some(view_contents_transform.clone()),
            matrix: TranslationTransform(10.0, 20.0),
            ..(*view_contents_transform).clone()
        });
        let document_css_transform = Arc::new(TransformPaintPropertyNode {
            lifecycle: PaintPropertyNodeLifecycle::default(),
            id: 92,
            parent: Some(document_pre_transform.clone()),
            matrix: TranslationTransform(30.0, 40.0),
            ..(*view_contents_transform).clone()
        });
        let mut document_fragment = FragmentPaintData::default();
        document_fragment.node_id = 2;
        let mut document = PaintTreeNode::default();
        document.SetOwnedFragmentForTesting(&document_fragment);
        document.properties.nodes = root.contents_properties.nodes.clone();
        document.properties.nodes.transform = document_css_transform.clone();
        document.pre_transform = document_pre_transform.clone();
        root.children.push(Box::new(document));

        let background_state = CanvasBackgroundPaintState(crate::paint_object::PaintObject::Fixture(&root), None);
        assert!(Arc::ptr_eq(
            &background_state.transform,
            &document_pre_transform,
        ));
        assert!(!Arc::ptr_eq(
            &background_state.transform,
            &document_css_transform,
        ));
        assert_eq!(
            CanvasBackgroundRectInState(crate::paint_object::PaintObject::Fixture(&root), None, false, &background_state),
            Some(PaintRect {
                x: -10.0,
                y: -20.0,
                width: 100.0,
                height: 80.0,
            })
        );
        assert_eq!(
            CanvasBackgroundPositioningBoxRectInState(
                crate::paint_object::PaintObject::Fixture(&root),
                None,
                BackgroundBox::kBorderBox,
                &background_state,
                PaintRect {
                    x: -10.0,
                    y: -20.0,
                    width: 100.0,
                    height: 80.0,
                },
            ),
            PaintRect {
                x: -10.0,
                y: -20.0,
                width: 100.0,
                height: 80.0,
            }
        );

        // Ignoring the document element's CSS transform makes this state the
        // same as LayoutView ContentsProperties, so ViewPainter folds the base
        // backdrop into DocumentBackground and omits RootBackdrop.
        root.children[0].pre_transform = view_contents_transform;
        root.is_root = true;
        let mut recording = crate::PaintRecording::default();
        {
            let context = RefCell::new(crate::paint_context::PaintContext::new(&mut recording));
            context.borrow_mut().BindPainterRegistry(crate::TestPainters());
            let paint_info = PaintInfo::new(&context, PaintPhase::kSelfBlockBackgroundOnly);
            BoxFragmentPainter::new(crate::paint_object::PaintObject::Fixture(&root), &context).Paint(&paint_info);
            context.borrow_mut().Finish();
        }
        assert!(recording.display_items.get(&crate::artifact_access::artifact_access()).iter().all(|item| {
            item.id.r#type != crate::display_item_id::DisplayItemIdType::kDocumentRootBackdrop
        }));
        let canvas_draw = recording
            .items
            .iter()
            .find(|item| {
                item.r#type == crate::DisplayItemType::kDrawRect
                    && item.phase == PaintPhase::kSelfBlockBackgroundOnly
            })
            .expect("combined canvas background drawing");
        assert_eq!(
            canvas_draw.color,
            Color {
                red: 0.6,
                green: 0.7,
                blue: 0.8,
                alpha: 1.0,
            }
        );
        assert!(canvas_draw.source_overwrite);
    }
}
