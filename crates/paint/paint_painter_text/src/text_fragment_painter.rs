//! Blink TextFragmentPainter. The box walk owns phase admission and order.
//! Text shadows, highlights, glyphs, decorations and markers share a recording.

use paint_painter_base::FragmentDisplayItemClientInfo as _;
use std::cell::RefCell;
use std::sync::Arc;

use crate::box_painter_base::{
    FragmentEnclosingRect, FragmentPaintOffset, FragmentSelfCullRect, IsVisibleInCullRect,
};
use crate::display_item_id::{DisplayItemId, DisplayItemIdType};
use crate::drawing_recorder::DrawingRecorder;
use crate::geometry_mapper::{MultiplyTransforms, TranslationTransform};
use crate::line_relative_rect::LineRelativeRect;
use crate::paint_auto_dark_mode::ElementRole;
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType, PaintPhase};
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use crate::paint_shader_resolver::{PrivacyPreservingPaintServer, ResolvePaintShader};
use crate::selection_bounds_recorder::SelectionBoundsRecorder;
use crate::text_decoration_pass::{Phase as TextDecorationPhase, TextDecorationPainter};
use crate::PaintRect;
use foundation::blink_geometry::transforms::affine_transform::AffineTransform;
use foundation::{
    LayoutUnit, PhysicalOffset, PhysicalRect, PhysicalSize, WritingMode as StyleWritingMode,
};
use layout::result::FragmentKind;
use layout::result::SelectionState;
use layout::values::ListStyleType;
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::style_paint_values as style_values;
use layout_style_paint::style_paint_values::ShadowValue;
use layout_style_paint::style_paint_values::SvgPaintOrder;
use layout_style_paint::visited_dependent_color::ColorLonghand;
use paint_input_types::layout_input::PaintShadow;
use paint_input_types::layout_input::{Offset, Size, TransformMatrix, WritingMode};
use paint_input_types::layout_input_types::Color;
use paint_input_types::paint_input::SvgPaintComponent;
use paint_input_types::{PaintGlyph, PaintResources};
use paint_painter_base::fragment_style::{
    FragmentStyle, InvertColorIfNeededForFragment, ShouldForceWhiteBackgroundForPrintEconomy,
    StyleIsVisible, StyleResolvedColor, StyleVisitedColor,
};
use prepaint::fragment_data::PrePaintFragmentData;

pub(super) struct TextFragmentPainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    fragment_data: Option<&'n PrePaintFragmentData>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> TextFragmentPainter<'n, 'f, 'c, 'o> {
    pub(super) fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self {
            node,
            context,
            fragment_data: node.FragmentData(),
        }
    }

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
        self.node.PixelSnappedRect(rect)
    }

    fn EnclosingRect(&self, rect: PaintRect) -> PaintRect {
        FragmentEnclosingRect(self.node, self.fragment_data, rect)
    }

    fn PixelSnappedOffset(&self, offset: Offset) -> Offset {
        self.node.PixelSnappedOffset(offset)
    }

    // box_fragment_painter.cc:2016-2021,2121-2132, drawing_recorder.cc:28-50.
    // Cull before recording a drawing. Once open, it must describe the
    // entire item, even when only part of it intersects today's cull rect.
    fn IsVisible(&self, rect: &PaintRect) -> bool {
        self.context.borrow().InDrawingRecorder()
            || IsVisibleInCullRect(FragmentSelfCullRect(self.node, self.fragment_data), rect)
    }

    pub(super) fn PaintText(&self, paint_info: &PaintInfo<'c, 'o>) {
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
        let selection_style =
            &layout::result::SelectionPaintingStyle::new(style, fragment.paint.TextTheme());
        let text_clip = phase == PaintPhase::kTextClip;
        let svg = fragment.SvgTextPaint();
        if svg.as_ref().is_some_and(|svg| svg.hidden) {
            return;
        }
        // Read the resident item facts once per text paint; each read walks
        // the live FragmentItem (FragmentItem::IsEllipsis, TextFitScale, ...).
        let text_item_facts = fragment.ViewTextItemFacts();
        if PaintContext::TextSource(self.node).is_none() && text_item_facts.2.is_none() {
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
            let scale = self
                .DocumentResources()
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
            let range = (
                state.start.max(fragment.ViewTextStart()?),
                state.end.min(end),
            );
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
                    || (FragmentStyle(fragment).UsedUserSelect()
                        == ::style_values::EUserSelect::kNone)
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
                (range_start < range_end)
                    .then_some(((range_start, range_end), selects_soft_line_break))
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
                && !(FragmentStyle(fragment).UsedUserSelect()
                    == ::style_values::EUserSelect::kNone))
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
        let stroke_color = StyleVisitedColor(computed_style, ColorLonghand::kWebkitTextStrokeColor);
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
            let unsnapped_x = self.PaintOffset().x + if text_item_facts.3 { 0.0 } else { 1.0 };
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
                    x: self.PaintOffset().x + text_item_facts.4 + shadow_offset.x,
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
                if {
                    static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                    *ENV_SWITCH
                        .get_or_init(|| std::env::var_os("RECHROM_TRACE_FONT_BINDING").is_some())
                } && !is_shadow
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
                context.Append(
                    op(DisplayItemType::kRestore, PaintRect::default()),
                    self.node,
                );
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
                physical_box_offset.y += source
                    .and_then(|cursor| cursor.TextLineSnapDelta())
                    .unwrap_or(0.0);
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
                let Some(start) = fragment.ViewTextStart() else {
                    return;
                };
                let Some(end) = fragment.ViewTextEnd() else {
                    return;
                };
                let range = (range.0.max(start), range.1.min(end));
                if range.0 >= range.1 {
                    return;
                }
                let Some(mut rect) = range_rect(range, false) else {
                    return;
                };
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
                }
                .max(1.0);
                rect.y += rect.height.trunc() - height;
                rect.height = height;
                let item = DisplayItem {
                    phase,
                    node_id: fragment.ViewNodeId(),
                    rect,
                    color,
                    ..Default::default()
                };
                for op in crate::decoration_line_painter::PaintCompositionUnderline(stroke, item) {
                    self.context.borrow_mut().Append(op, self.node);
                }
            };
            let mut has_clauses = false;
            for marker in markers.iter().filter(|m| m.node_id == node_id) {
                has_clauses = true;
                if let Some(stroke) = marker.underline {
                    let color = marker
                        .underline_color
                        .map_or(text_fill_color, style_values::ColorValue);
                    paint_clause((marker.start, marker.end), stroke, marker.thick, color);
                }
            }
            // Text controls without IME spans carry just the marked range.
            if !has_clauses && control.is_some() {
                if let Some(range) = composition {
                    paint_clause(
                        range,
                        foundation::StrokeStyle::kSolidStroke,
                        false,
                        text_fill_color,
                    );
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
        let color = InvertColorIfNeededForFragment(fragment, color, ElementRole::kForeground);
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

    // Chromium: text_combine_painter.cc:36-107. BoxFragmentPainter invokes
    // this after descendants and self-outline, with the wrapper's scale/skew
    // transform already restored by paint_walk.
    pub(super) fn PaintTextCombine(&self, paint_info: &PaintInfo<'c, 'o>) {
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
    pub(super) fn PaintBackplate(&self) {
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

fn FragmentVisualRect(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> PaintRect {
    let fragment = node.Fragment().expect("paint tree node has a fragment");
    // core/paint/text_fragment_painter.cc:422-431. Layout owns the parent SVG
    // visual bound, already including glyph transforms, stroke and shadow.
    let mut paint_offset = FragmentPaintOffset(node, fragment_data);
    if let Some(svg) = fragment.SvgTextPaint() {
        return FragmentEnclosingRect(
            node,
            fragment_data,
            PaintRect {
                x: paint_offset.x + svg.visual_rect.offset.x,
                y: paint_offset.y + svg.visual_rect.offset.y,
                width: svg.visual_rect.size.width,
                height: svg.visual_rect.size.height,
            },
        );
    }
    // text_fragment_painter.cc:98-99 shares this physical-line snap with the
    // text origin; moving the glyphs must move their visual rect as well.
    paint_offset.y += node
        .SourceCursor()
        .and_then(|cursor| cursor.TextLineSnapDelta())
        .unwrap_or(0.0);
    if let Some(rect) = fragment.ViewSelfInkOverflow() {
        return FragmentEnclosingRect(
            node,
            fragment_data,
            PaintRect {
                x: paint_offset.x + rect.offset.x,
                y: paint_offset.y + rect.offset.y,
                width: rect.size.width,
                height: rect.size.height,
            },
        );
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
    let fragment = node.Fragment().expect("paint tree node has a fragment");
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
        Self::Slice(glyphs, |index| {
            index >= self.selected_start && index < self.selection.1
        })
    }

    fn Originating(&self, glyphs: &Arc<Vec<PaintGlyph>>) -> Option<Arc<Vec<PaintGlyph>>> {
        Self::Slice(glyphs, |index| {
            index < self.selection.0 || index >= self.trailing_start
        })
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
    let fragment = node.Fragment().expect("paint tree node has a fragment");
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

pub(super) fn TextPaintOrigin(node: PaintObject<'_, '_>) -> Offset {
    TextPaintOriginFor(node, node.FragmentData())
}

/// TextPaintOrigin with the painted item's FragmentData already resolved.
fn TextPaintOriginFor(
    node: PaintObject<'_, '_>,
    fragment_data: Option<&PrePaintFragmentData>,
) -> Offset {
    let mut origin = FragmentPaintOffset(node, fragment_data);
    let fragment = node.Fragment().expect("paint tree node has a fragment");
    if let Some(svg) = fragment.SvgTextPaint() {
        origin.x += svg.glyph_origin.x;
        origin.y += svg.glyph_origin.y;
    }
    origin.x += fragment.ViewTextItemFacts().4;
    origin
}

/// `style.TextShadow()` (computed_style.h), resolved against the live text color.
fn StyleTextShadows(style: &ComputedStyle) -> impl DoubleEndedIterator<Item = PaintShadow> + '_ {
    let list = unsafe { style.TextShadow().as_ref() };
    list.into_iter()
        .flat_map(|list| list.Shadows().iter())
        .map(move |shadow| ShadowValue(style, shadow))
}

#[cfg(test)]
mod tests {
    use super::*;
    use layout::result::FragmentPaintData;
    use prepaint::PaintTreeNode;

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
}
