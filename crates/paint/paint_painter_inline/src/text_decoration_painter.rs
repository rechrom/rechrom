//! Text-decoration line passes and retained display-item recording.
//!
//! Painter family: inline (core/paint/text_decoration_painter.cc). The pass
//! protocol (`TextDecorationPainter`: Begin, PaintExceptLineThrough,
//! PaintOnlyLineThrough) is `paint_painter_base::text_decoration_pass`,
//! driven by the box family's text painter; each line pass reaches
//! [`PaintTextDecorationLines`] through the PainterRegistry.

#![allow(non_snake_case)]


use foundation::{LayoutUnit, PhysicalRect};
use ::style_values::{TextDecorationLine};
use ::style_values::{ETextDecorationSkipInk, ETextDecorationStyle, TextDecorationThickness};
use foundation::{FloatValueForLength};
use layout::result::SvgTextDecorationSource;
use layout_style::style::applied_text_decoration::AppliedTextDecoration;
use layout_style::style::computed_style::ComputedStyle;
use layout_style_paint::style_paint_values as style_values;
use paint_input_types::layout_input::{
    Offset, PaintShadow, Size, TextDecorationStyle, WritingMode,
};
use paint_input_types::layout_input_types::Color;
// Chromium reads LayoutTheme's platform marker colours directly while painting
// spelling/grammar decorations (core/paint/text_decoration_info.cc:637-656).
use layout::object::LayoutTheme;
use paint_input_types::paint_input::SvgPaintComponent;
use layout::result::{CurrentSpellingGrammarLineStyle, CurrentSpellingGrammarThickness};
use crate::paint_object::PaintObject;

use crate::paint_object::FragmentPaintOffset;
use crate::box_painter_base::{IsVisible, TextPaintOrigin};
use crate::decoration_line_painter::{
    Bounds as DecorationBounds, DecorationGeometry, DecorationLinePainter, StrokeStyle,
};
use crate::line_relative_rect::LineRelativeRect;
use crate::paint_auto_dark_mode::{ElementRole, InvertColorIfNeededForStyle};
use crate::paint_engine::{DecorationPaintPass, DisplayItem, DisplayItemType, PaintPhase};
use crate::paint_shader_resolver::{PrivacyPreservingPaintServer, ResolvePaintShader};
pub use crate::text_decoration_pass::{Phase, TextDecorationPainter};
use crate::PaintRect;

/// One line pass of a [`TextDecorationPainter`]: TextDecorationPainter's
/// HasAnyLine / ClipIfNeeded / Paint / RestoreClip
/// (text_decoration_painter.cc:149-285) over the painter's borrowed state.
struct TextDecorationLines<'p, 'n, 'f, 'c, 'o> {
    painter: &'p TextDecorationPainter<'n, 'f, 'c, 'o>,
}

impl<'n, 'f, 'c, 'o> std::ops::Deref for TextDecorationLines<'_, 'n, 'f, 'c, 'o> {
    type Target = TextDecorationPainter<'n, 'f, 'c, 'o>;
    #[inline]
    fn deref(&self) -> &Self::Target {
        self.painter
    }
}

/// The PainterRegistry's `paint_text_decoration_lines`: the body of
/// TextDecorationPainter::PaintExceptLineThrough (`line_through` false,
/// text_decoration_painter.cc:256-270) or PaintOnlyLineThrough (true,
/// text_decoration_painter.cc:273-285).
pub fn PaintTextDecorationLines(painter: &TextDecorationPainter<'_, '_, '_, '_>, line_through: bool) {
    let lines = TextDecorationLines { painter };
    if lines.HasAnyLine(line_through) {
        let clipped = lines.ClipIfNeeded();
        lines.Paint(line_through);
        lines.RestoreClip(clipped);
    }
}

// Source: text_shadow_painter.cc:36-60 over `style.TextShadow()` (the
// TextPaintStyle shadow of text_painter.cc / HighlightPaintingStyle), read
// from the live ComputedStyle and resolved against that style's current
// color. `None` (a highlight layer without a pseudo style) paints no shadow.
fn EffectiveTextShadows(style: Option<&ComputedStyle>, text_clip: bool) -> Vec<PaintShadow> {
    if text_clip {
        return Vec::new();
    }
    let Some(style) = style else {
        return Vec::new();
    };
    let Some(list) = (unsafe { style.TextShadow().as_ref() }) else {
        return Vec::new();
    };
    FilterTextShadows(
        list.Shadows()
            .iter()
            .map(|shadow| style_values::ShadowValue(style, shadow)),
    )
}

// Source: text_shadow_painter.cc:36-60. Transparent shadows do not create a
// filter branch; effective shadows are reversed to retain CSS paint order.
fn FilterTextShadows(
    shadows: impl DoubleEndedIterator<Item = PaintShadow> + ExactSizeIterator,
) -> Vec<PaintShadow> {
    let mut effective = Vec::with_capacity(shadows.len());
    for shadow in shadows.rev() {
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
            panic!("text decoration shadow geometry is invalid");
        }
        effective.push(shadow);
    }
    effective
}

/// The style whose decorations the painted text draws: the fragment's live
/// `Style()` (its ::first-line variant for first-line items;
/// text_fragment_painter.cc), or, for an anonymous LayoutTextCombine, its
/// parent inline's style (text_combine_painter.cc:35-48,
/// `text_combine.Parent()->StyleRef()`).
fn DecorationTextStyle<'n>(node: PaintObject<'n, '_>) -> &'n ComputedStyle {
    if let Some(object) = node.SourceCursor().and_then(|cursor| cursor.ViewLayoutObject()) {
        if object.IsLayoutTextCombine() {
            if let Some(parent) = unsafe { object.Parent().as_ref() } {
                return parent.StyleRef();
            }
        }
    }
    node.Style()
}

#[inline]
fn HasLine(lines: TextDecorationLine, line: TextDecorationLine) -> bool {
    (lines & line) != TextDecorationLine::kNone
}

// ComputedStyle's ETextDecorationStyle as the recorded decoration style
// (text_decoration_info.cc:233-247 reads AppliedTextDecoration::Style()).
fn DecorationStyleValue(style: ETextDecorationStyle) -> TextDecorationStyle {
    match style {
        ETextDecorationStyle::kSolid => TextDecorationStyle::kSolid,
        ETextDecorationStyle::kDouble => TextDecorationStyle::kDouble,
        ETextDecorationStyle::kDotted => TextDecorationStyle::kDotted,
        ETextDecorationStyle::kDashed => TextDecorationStyle::kDashed,
        ETextDecorationStyle::kWavy => TextDecorationStyle::kWavy,
    }
}

/// The `::selection` highlight's decoration color for `decoration`
/// (core/highlight/highlight_style_utils.cc:385-402,
/// HighlightStyleUtils::SelectionTextDecoration): the originating style's
/// last applied decoration, replaced by the pseudo style's last one when both
/// draw the same lines; the selection layer colors it with the pseudo style's
/// resolved text-decoration-color. None without a `::selection` style or
/// when `decoration` draws other lines.
fn SelectionDecorationColor(
    style: &ComputedStyle,
    decoration: &AppliedTextDecoration,
) -> Option<Color> {
    let pseudo = unsafe { style.HighlightData().Selection().as_ref() }?;
    let mut selected = style.AppliedTextDecorations().last()?;
    if let Some(pseudo_decoration) = pseudo.AppliedTextDecorations().last() {
        if pseudo_decoration.Lines() == selected.Lines() {
            selected = pseudo_decoration;
        }
    }
    (selected.Lines() == decoration.Lines())
        .then(|| style_values::StyleColor(pseudo, pseudo.TextDecorationColor()))
}

impl<'n, 'f, 'c, 'o> TextDecorationLines<'_, 'n, 'f, 'c, 'o> {
    fn ResolveSvgContext(
        &self,
        style: &ComputedStyle,
        stroke: bool,
    ) -> Option<crate::svg_context_paints::ResolvedContextPaint> {
        let paints = self.svg_context_paints?;
        // SVGObjectPainter::PreparePaint over the decorating style itself.
        let info = crate::paint_info::PaintInfo::new(self.context, self.paint_phase);
        crate::svg_context_paints::ResolveFor(style, stroke, &info.WithSvgContextPaints(paints))
    }

    // Source: text_decoration_painter.cc:256-285 (HasAnyLine over the
    // decoration info's AppliedTextDecorations). An SVG inline text reads the
    // decorating object's style (text_painter.cc:743-787).
    fn HasAnyLine(&self, line_through: bool) -> bool {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        if fragment.ViewTextItemFacts().0 {
            return false;
        }
        let fragment_style = DecorationTextStyle(self.node);
        let style = fragment
            .paint
            .SvgTextDecorationSource(fragment_style)
            .map_or(fragment_style, |source| source.style);
        style.AppliedTextDecorations().iter().any(|decoration| {
            let lines = decoration.Lines();
            if line_through {
                HasLine(lines, TextDecorationLine::kLineThrough)
            } else {
                HasLine(lines, TextDecorationLine::kUnderline)
                    || HasLine(lines, TextDecorationLine::kOverline)
                    || HasLine(lines, TextDecorationLine::kSpellingError)
                    || HasLine(lines, TextDecorationLine::kGrammarError)
            }
        })
    }

    // Source: text_decoration_painter.cc:149-285. GraphicsContext state is
    // retained as DisplayItems; glyph ordering remains at the caller exactly
    // where Chromium's TextFragmentPainter invokes these two public passes.
    fn Paint(&self, line_through: bool) {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // The painted fragment's live style: its ::first-line variant for
        // first-line items (text_fragment_painter.cc reads `fragment.Style()`).
        let style = DecorationTextStyle(self.node);
        // GraphicsContext's ScopedAutoDarkModeState, which PrePaint applies to
        // the node; it is paint state, not a ComputedStyle value.
        let auto_dark_mode_paused = fragment.AutoDarkModePaused();
        let text_clip = self.paint_phase == PaintPhase::kTextClip;
        let glyph_runs = self.context.borrow_mut().TextGlyphRuns(self.node);
        let metrics = glyph_runs
            .first()
            .map(|run| {
                let text_fit_scale = if fragment.IsSvgText() {
                    1.0
                } else {
                    fragment.ViewTextItemFacts().1
                };
                (
                    run.font_size * text_fit_scale,
                    run.ascent * text_fit_scale,
                    run.baseline,
                    run.underline_thickness
                        .map(|thickness| thickness * text_fit_scale),
                    run.writing_mode,
                )
            })
            .or_else(|| {
                fragment.paint.TextCombine().map(|combine| {
                    (
                        combine.font_size,
                        combine.text_top_offset,
                        combine.text_top_offset,
                        None,
                        WritingMode::from(style.GetWritingMode()),
                    )
                })
            });
        let Some((font_size, ascent, baseline, from_font_thickness, writing_mode)) = metrics else {
            return;
        };
        let origin = TextPaintOrigin(self.node);
        let paint_size = TextPaintSize(self.node);
        let physical_decoration_rect = PhysicalRect::from_units(
            LayoutUnit::from_f64(origin.x),
            LayoutUnit::from_f64(origin.y),
            LayoutUnit::from_f64(paint_size.width),
            LayoutUnit::from_f64(paint_size.height),
        );
        let horizontal = writing_mode == WritingMode::kHorizontalTb;
        let decoration_rect =
            LineRelativeRect::CreateFromLineBox(&physical_decoration_rect, horizontal);
        let x = decoration_rect.LineLeft().ToDouble();
        let y = decoration_rect.LineOver().ToDouble();
        let inline_size = decoration_rect.InlineSize().ToDouble();
        let block_size = decoration_rect.BlockSize().ToDouble();
        // The SVG decorating object (text_painter.cc:743-787): its live style
        // supplies the decorations, fill, stroke and paint order.
        let svg_decoration: Option<SvgTextDecorationSource<'_>> =
            fragment.paint.SvgTextDecorationSource(style);
        // Its `url()` paint servers (text_painter.cc:766-787 →
        // SVGObjectPainter(*decoration_object).PreparePaint →
        // LayoutSVGResourcePaintServer::ApplyShader), read through the
        // decorating object's SVGResources and shared by `Arc`; none when
        // the reference names no paint server. The decoration rect is the
        // reference box; the shader is placed on each line below.
        let svg_decoration_server =
            |stroke: bool| -> Option<std::sync::Arc<paint_input_types::paint_input::SvgPaintServer>> {
                let decorating_style = svg_decoration?.style;
                let paint = if stroke {
                    decorating_style.StrokePaint()
                } else {
                    decorating_style.FillPaint()
                };
                if !paint.HasUrl() {
                    return None;
                }
                let resources = fragment.paint.SvgTextDecorationResources(style)?;
                let reference_box = crate::svg_context_paints::SvgReferenceRect(PaintRect {
                    x: origin.x,
                    y: origin.y,
                    width: paint_size.width,
                    height: paint_size.height,
                });
                if stroke {
                    resources.StrokeShader(reference_box, decorating_style.StrokeOpacity())
                } else {
                    resources.FillShader(reference_box, decorating_style.FillOpacity())
                }
            };
        let svg_decoration_fill_server = svg_decoration_server(false);
        let svg_decoration_stroke_server = svg_decoration_server(true);
        let decoration_style: &ComputedStyle = svg_decoration.map_or(style, |source| source.style);
        // text_decoration_info.cc: the skip-ink of the style that owns the
        // applied decorations.
        let decoration_skip_ink = decoration_style.TextDecorationSkipInk();
        let effective_zoom = style.EffectiveZoom();
        let paint_decoration =
            |decoration: &AppliedTextDecoration, shadow_filters: Option<&[PaintShadow]>| {
                let lines = decoration.Lines();
                let underline = HasLine(lines, TextDecorationLine::kUnderline);
                let overline = HasLine(lines, TextDecorationLine::kOverline);
                let has_line_through = HasLine(lines, TextDecorationLine::kLineThrough);
                let spelling_error = HasLine(lines, TextDecorationLine::kSpellingError);
                let spelling_or_grammar =
                    spelling_error || HasLine(lines, TextDecorationLine::kGrammarError);
                if if line_through {
                    !has_line_through
                } else {
                    !underline && !overline && !spelling_or_grammar
                } {
                    return;
                }
                // AppliedTextDecoration::UnderlineOffset(): only a fixed
                // length carries an offset here; `auto` selects the
                // thickness-based default (text_decoration_offset.cc).
                let underline_offset_length = decoration.UnderlineOffset();
                let underline_offset = if underline_offset_length.IsFixed() {
                    f64::from(underline_offset_length.Pixels())
                } else {
                    0.0
                };
                let underline_offset_auto = underline_offset_length.IsAuto();
                let skip_ink = decoration_skip_ink;
                let originating_color = if spelling_or_grammar {
                    let marker = if spelling_error {
                        LayoutTheme::GetTheme().PlatformSpellingMarkerUnderlineColor()
                    } else {
                        LayoutTheme::GetTheme().PlatformGrammarMarkerUnderlineColor()
                    };
                    let (red, green, blue) = marker.ToSRGB();
                    Color {
                        red,
                        green,
                        blue,
                        alpha: marker.Alpha(),
                    }
                } else {
                    style_values::ColorValue(decoration.GetColor())
                };
                let phase_color = if self.phase == Phase::Selection {
                    if spelling_or_grammar {
                        originating_color
                    } else {
                        SelectionDecorationColor(style, decoration).unwrap_or(originating_color)
                    }
                } else {
                    originating_color
                };
                let color = LineColorForPhase(phase_color, shadow_filters.is_some(), text_clip);
                let auto_thickness = font_size / 10.0;
                let used_thickness = if spelling_or_grammar {
                    f64::from(CurrentSpellingGrammarThickness(effective_zoom))
                } else {
                    ResolveDecorationThickness(
                        &decoration.Thickness(),
                        font_size,
                        from_font_thickness,
                        fragment.IsSvgText(),
                    )
                };
                let (resolved_style, marker_antialias, marker_wave) = if spelling_or_grammar {
                    let (style, antialias, wave) = CurrentSpellingGrammarLineStyle(effective_zoom);
                    let style = match style {
                        StrokeStyle::kSolidStroke => TextDecorationStyle::kSolid,
                        StrokeStyle::kDottedStroke => TextDecorationStyle::kDotted,
                        StrokeStyle::kWavyStroke => TextDecorationStyle::kWavy,
                        StrokeStyle::kDashedStroke | StrokeStyle::kDoubleStroke => {
                            unreachable!("spelling marker platform style")
                        }
                    };
                    (style, antialias, wave)
                } else {
                    (DecorationStyleValue(decoration.Style()), false, None)
                };
                let paint_line = |line: PaintRect,
                                  skip_ink: ETextDecorationSkipInk,
                                  double_offset: f64,
                                  wavy_offset: f64| {
                    let thickness = used_thickness;
                    if !underline_offset.is_finite() {
                        panic!("text decoration geometry is invalid");
                    }
                    let make_items = |item_color: Color,
                                      shadow_offset: Offset,
                                      blur_radius: f64,
                                      is_shadow: bool,
                                      paint_pass: DecorationPaintPass,
                                      svg_paint_style: Option<SvgTextDecorationSource<'_>>,
                                      use_shader: bool| {
                        let attach_ink_skip_bounds =
                            |mut items: Vec<DisplayItem>, geometry: &DecorationGeometry| {
                                if skip_ink != ETextDecorationSkipInk::kNone && horizontal {
                                    let mut bounds = DecorationBounds(geometry);
                                    // Wavy geometry is built at a local 0,0 and
                                    // DecorationLinePainter places its PaintRecord
                                    // at `line`; the other styles already retain
                                    // physical coordinates in their geometry.
                                    if geometry.style == StrokeStyle::kWavyStroke {
                                        bounds.Offset(line.x as f32, line.y as f32);
                                    }
                                    let bounds = PaintRect {
                                        x: f64::from(bounds.x()),
                                        y: f64::from(bounds.y()),
                                        width: f64::from(bounds.width()),
                                        height: f64::from(bounds.height()),
                                    };
                                    for item in &mut items {
                                        item.decoration_ink_bounds = Some(bounds);
                                    }
                                }
                                items
                            };
                        let mut item = DisplayItem {
                            r#type: if resolved_style == TextDecorationStyle::kWavy {
                                DisplayItemType::kStrokeWavyLine
                            } else {
                                DisplayItemType::kStrokeLine
                            },
                            phase: self.paint_phase,
                            node_id: fragment.ViewNodeId(),
                            rect: line,
                            color: item_color,
                            decoration_style: resolved_style,
                            stroke_width: thickness,
                            decoration_thickness: thickness,
                            shadow_offset,
                            blur_radius,
                            is_shadow,
                            is_text_decoration: true,
                            skip_ink,
                            decoration_ink_baseline: y + baseline,
                            decoration_text_origin: origin,
                            decoration_text_fit_scale: if fragment.IsSvgText() {
                                1.0
                            } else {
                                fragment.ViewTextItemFacts().1
                            },
                            decoration_ink_runs: if skip_ink != ETextDecorationSkipInk::kNone {
                                std::sync::Arc::clone(&glyph_runs)
                            } else {
                                Default::default()
                            },
                            decoration_paint_pass: paint_pass,
                            ..Default::default()
                        };
                        item.antialias |= marker_antialias;
                        if let Some(svg_style) = svg_paint_style {
                            item.antialias = true;
                            if paint_pass == DecorationPaintPass::SvgStroke {
                                item.stroke_width =
                                    style_values::SvgStrokeWidth(svg_style.style);
                                item.dash_intervals =
                                    style_values::SvgStrokeDashArray(svg_style.style);
                                item.dash_offset =
                                    style_values::SvgStrokeDashOffset(svg_style.style);
                                item.svg_line_cap =
                                    style_values::SvgStrokeLineCapValue(svg_style.style);
                                item.svg_line_join =
                                    style_values::SvgStrokeLineJoinValue(svg_style.style);
                                item.miter_limit =
                                    style_values::SvgStrokeMiterLimit(svg_style.style);
                            }
                            let context_paint = self.ResolveSvgContext(
                                svg_style.style,
                                paint_pass == DecorationPaintPass::SvgStroke,
                            );
                            let server = match paint_pass {
                                DecorationPaintPass::SvgFill => {
                                    svg_decoration_fill_server.as_deref()
                                }
                                DecorationPaintPass::SvgStroke => {
                                    svg_decoration_stroke_server.as_deref()
                                }
                                DecorationPaintPass::Html => None,
                            };
                            let server = context_paint
                                .as_ref()
                                .map_or(server, |paint| paint.server.as_ref());
                            if use_shader {
                                if let Some(server) = server {
                                    let shader = if let Some(context) = &context_paint {
                                        crate::svg_context_paints::ResolveShader(
                                            context,
                                            self.node.DocumentResources().map(|resources| &**resources),
                                            self.privacy_preserving,
                                        )
                                        .expect("admitted SVG decoration context server")
                                    } else {
                                        ResolvePaintShader(
                                            server,
                                            self.node.DocumentResources().map(|resources| &**resources),
                                            Offset {
                                                x: line.x,
                                                y: line.y,
                                            },
                                            Some(Size {
                                                width: line.width,
                                                height: thickness,
                                            }),
                                        )
                                    };
                                    if let Some(mut shader) = PrivacyPreservingPaintServer(
                                        &shader,
                                        self.privacy_preserving,
                                    ) {
                                        if auto_dark_mode_paused {
                                            shader.apply_dark_mode = false;
                                        }
                                        item.paint_shader = Some(shader);
                                    }
                                }
                            }
                        }
                        if item.paint_shader.is_none() {
                            item.color = InvertColorIfNeededForStyle(
                                svg_paint_style.map_or(style, |source| source.style),
                                auto_dark_mode_paused,
                                item.color,
                                ElementRole::kForeground,
                            );
                        }
                        if writing_mode == WritingMode::kHorizontalTb
                            && matches!(
                                resolved_style,
                                TextDecorationStyle::kDashed | TextDecorationStyle::kDotted
                            )
                        {
                            let stroke_style = match resolved_style {
                                TextDecorationStyle::kDashed => StrokeStyle::kDashedStroke,
                                TextDecorationStyle::kDotted => StrokeStyle::kDottedStroke,
                                _ => unreachable!(),
                            };
                            let mut geometry = DecorationGeometry::Make(
                                stroke_style,
                                &gfx::RectF::new(
                                    gfx::PointF::new(line.x as f32, line.y as f32),
                                    gfx::SizeF::new(line.width as f32, thickness as f32),
                                ),
                                0.0,
                                0.0,
                                None,
                            );
                            geometry.antialias = true;
                            return attach_ink_skip_bounds(
                                DecorationLinePainter::Paint(&geometry, line, item),
                                &geometry,
                            );
                        }
                        if resolved_style == TextDecorationStyle::kWavy {
                            let logical_width = if writing_mode == WritingMode::kHorizontalTb {
                                line.width
                            } else {
                                line.height
                            };
                            let mut geometry = DecorationGeometry::Make(
                                StrokeStyle::kWavyStroke,
                                &gfx::RectF::new(
                                    gfx::PointF::new(0.0, 0.0),
                                    gfx::SizeF::new(logical_width as f32, thickness as f32),
                                ),
                                double_offset as f32,
                                wavy_offset as f32,
                                marker_wave.as_ref(),
                            );
                            geometry.antialias = marker_antialias || !spelling_or_grammar;
                            return attach_ink_skip_bounds(
                                DecorationLinePainter::Paint(&geometry, line, item),
                                &geometry,
                            );
                        }
                        if writing_mode == WritingMode::kHorizontalTb
                            && matches!(
                                resolved_style,
                                TextDecorationStyle::kSolid | TextDecorationStyle::kDouble
                            )
                        {
                            let stroke_style = if resolved_style == TextDecorationStyle::kDouble {
                                StrokeStyle::kDoubleStroke
                            } else {
                                StrokeStyle::kSolidStroke
                            };
                            let geometry = DecorationGeometry::Make(
                                stroke_style,
                                &gfx::RectF::new(
                                    gfx::PointF::new(line.x as f32, line.y as f32),
                                    gfx::SizeF::new(line.width as f32, thickness as f32),
                                ),
                                double_offset as f32,
                                0.0,
                                None,
                            );
                            return attach_ink_skip_bounds(
                                DecorationLinePainter::Paint(&geometry, line, item),
                                &geometry,
                            );
                        }
                        vec![item]
                    };
                    let mut paint_passes = Vec::new();
                    if text_clip || svg_decoration.is_none() {
                        paint_passes.push((DecorationPaintPass::Html, color, None));
                    } else if let Some(svg_style) = svg_decoration {
                        let fill_context = self.ResolveSvgContext(svg_style.style, false);
                        let stroke_context = self.ResolveSvgContext(svg_style.style, true);
                        let fill = fill_context.as_ref().map_or_else(
                            || style_values::SvgFill(svg_style.style),
                            |paint| paint.color,
                        );
                        let stroke = stroke_context.as_ref().map_or_else(
                            || style_values::SvgStroke(svg_style.style),
                            |paint| paint.color,
                        );
                        let fill_server = fill_context
                            .as_ref()
                            .map_or(svg_decoration_fill_server.as_deref(), |paint| {
                                paint.server.as_ref()
                            });
                        let stroke_server = stroke_context
                            .as_ref()
                            .map_or(svg_decoration_stroke_server.as_deref(), |paint| {
                                paint.server.as_ref()
                            });
                        for component in style_values::SvgPaintOrder(svg_style.style) {
                            if component == SvgPaintComponent::kFill
                                && (fill_server.is_some()
                                    || fill.is_some_and(|fill| fill.alpha > 0.0))
                                && !paint_passes
                                    .iter()
                                    .any(|pass| pass.0 == DecorationPaintPass::SvgFill)
                            {
                                paint_passes.push((
                                    DecorationPaintPass::SvgFill,
                                    fill.unwrap_or_default(),
                                    Some(svg_style),
                                ));
                            } else if component == SvgPaintComponent::kStroke
                                && style_values::SvgStrokeWidth(svg_style.style) > 0.0
                                && (stroke_server.is_some()
                                    || stroke.is_some_and(|stroke| stroke.alpha > 0.0))
                                && !paint_passes
                                    .iter()
                                    .any(|pass| pass.0 == DecorationPaintPass::SvgStroke)
                            {
                                paint_passes.push((
                                    DecorationPaintPass::SvgStroke,
                                    stroke.unwrap_or_default(),
                                    Some(svg_style),
                                ));
                            }
                        }
                    }
                    if let Some(shadows) = shadow_filters {
                        let Some((paint_pass, _, svg_style)) = paint_passes.first().copied() else {
                            return;
                        };
                        for item in make_items(
                            LineColorForPhase(color, true, text_clip),
                            Offset::default(),
                            0.0,
                            false,
                            paint_pass,
                            svg_style,
                            false,
                        ) {
                            let visible = shadows.iter().any(|shadow| {
                                let mut bounds = PaintRect {
                                    x: item.rect.x + shadow.offset.x,
                                    y: item.rect.y + shadow.offset.y,
                                    width: item.rect.width,
                                    height: item.rect.height,
                                };
                                let outset = 1.5 * shadow.blur_radius + thickness;
                                bounds.x -= outset;
                                bounds.y -= outset;
                                bounds.width += 2.0 * outset;
                                bounds.height += 2.0 * outset;
                                IsVisible(self.node, &bounds)
                            });
                            if visible {
                                self.context.borrow_mut().Append(item, self.node);
                            }
                        }
                        return;
                    }
                    for (paint_pass, pass_color, svg_style) in paint_passes {
                        for item in make_items(
                            pass_color,
                            Offset::default(),
                            0.0,
                            false,
                            paint_pass,
                            svg_style,
                            true,
                        ) {
                            let mut bounds = item.rect;
                            bounds.x -= thickness;
                            bounds.y -= thickness;
                            bounds.width += 2.0 * thickness;
                            bounds.height += 2.0 * thickness;
                            if IsVisible(self.node, &bounds) {
                                self.context.borrow_mut().Append(item, self.node);
                            }
                        }
                    }
                };
                if line_through {
                    if horizontal {
                        paint_line(
                            PaintRect {
                                x,
                                y: y + 2.0 * ascent / 3.0 - used_thickness / 2.0,
                                width: inline_size,
                                height: 0.0,
                            },
                            ETextDecorationSkipInk::kNone,
                            (used_thickness + 1.0).floor(),
                            0.0,
                        );
                    } else {
                        paint_line(
                            PaintRect {
                                x: x + block_size / 2.0,
                                y,
                                width: 0.0,
                                height: inline_size,
                            },
                            ETextDecorationSkipInk::kNone,
                            (used_thickness + 1.0).floor(),
                            0.0,
                        );
                    }
                    return;
                }
                if spelling_or_grammar {
                    let baseline_offset = (used_thickness / 2.0).ceil().max(1.0);
                    let wavy_offset = used_thickness + 1.0;
                    if horizontal {
                        paint_line(
                            PaintRect {
                                x,
                                y: y + baseline + baseline_offset,
                                width: inline_size,
                                height: 0.0,
                            },
                            ETextDecorationSkipInk::kNone,
                            used_thickness + 1.0,
                            wavy_offset,
                        );
                    } else {
                        let direction = if writing_mode == WritingMode::kVerticalRl {
                            -1.0
                        } else {
                            1.0
                        };
                        paint_line(
                            PaintRect {
                                x: if direction < 0.0 { x } else { x + block_size },
                                y,
                                width: 0.0,
                                height: inline_size,
                            },
                            ETextDecorationSkipInk::kNone,
                            used_thickness + 1.0,
                            wavy_offset,
                        );
                    }
                    return;
                }
                if overline {
                    if horizontal {
                        paint_line(
                            PaintRect {
                                x,
                                y: y + auto_thickness / 2.0,
                                width: inline_size,
                                height: 0.0,
                            },
                            skip_ink,
                            -(used_thickness + 1.0),
                            -(used_thickness + 1.0),
                        );
                    } else {
                        let line_x = if writing_mode == WritingMode::kVerticalRl {
                            x + block_size
                        } else {
                            x
                        };
                        paint_line(
                            PaintRect {
                                x: line_x,
                                y,
                                width: 0.0,
                                height: inline_size,
                            },
                            skip_ink,
                            -(used_thickness + 1.0),
                            -(used_thickness + 1.0),
                        );
                    }
                }
                if underline {
                    if horizontal {
                        let baseline_offset = if underline_offset_auto {
                            (used_thickness / 2.0).ceil().max(1.0)
                        } else {
                            underline_offset.round()
                        };
                        let wavy_offset = used_thickness + 1.0;
                        paint_line(
                            PaintRect {
                                x,
                                y: y + baseline + baseline_offset,
                                width: inline_size,
                                height: 0.0,
                            },
                            skip_ink,
                            used_thickness + 1.0,
                            wavy_offset,
                        );
                    } else {
                        let direction = if writing_mode == WritingMode::kVerticalRl {
                            -1.0
                        } else {
                            1.0
                        };
                        let line_x = (if direction < 0.0 { x } else { x + block_size })
                            + direction * underline_offset;
                        paint_line(
                            PaintRect {
                                x: line_x,
                                y,
                                width: 0.0,
                                height: inline_size,
                            },
                            skip_ink,
                            used_thickness + 1.0,
                            used_thickness + 1.0,
                        );
                    }
                }
            };
        let paint_all_decorations = |shadow| {
            for decoration in decoration_style.AppliedTextDecorations().iter() {
                paint_decoration(decoration, shadow);
            }
        };
        // The highlight layer's shadows (HighlightStyleUtils::
        // HighlightPaintingStyle, highlight_style_utils.cc:405-535): it resets
        // text-shadow and takes the `::selection` pseudo style's own, so a
        // selection without that pseudo style paints none.
        let shadow_style = if self.phase == Phase::Selection {
            unsafe { style.HighlightData().Selection().as_ref() }
        } else {
            Some(decoration_style)
        };
        // text_decoration_painter.cc:162-216,228-253 and
        // text_shadow_painter.cc:36-74. Draw the complete black source batch
        // once into a filtered layer; the parallel shadow-only branches merge
        // its alpha before the ordinary foreground batch is recorded.
        let shadows = EffectiveTextShadows(shadow_style, text_clip);
        if !shadows.is_empty() {
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayerFilter,
                    phase: self.paint_phase,
                    node_id: fragment.ViewNodeId(),
                    text_shadow_filters: shadows.clone(),
                    ..Default::default()
                },
                self.node,
            );
            paint_all_decorations(Some(&shadows));
            self.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase: self.paint_phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                self.node,
            );
        }
        paint_all_decorations(None);
    }

    // Source: text_decoration_painter.cc:312-323. GraphicsContext save/clip is
    // represented by the package's retained state DisplayItems.
    fn ClipIfNeeded(&self) -> bool {
        let Some(rect) = self.clip_rect else {
            return false;
        };
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let mut context = self.context.borrow_mut();
        context.Append(
            DisplayItem {
                r#type: DisplayItemType::kSave,
                phase: self.paint_phase,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            self.node,
        );
        context.Append(
            DisplayItem {
                r#type: if self.phase == Phase::Selection {
                    DisplayItemType::kClipRect
                } else {
                    DisplayItemType::kClipOutRect
                },
                phase: self.paint_phase,
                node_id: fragment.ViewNodeId(),
                rect,
                ..Default::default()
            },
            self.node,
        );
        true
    }

    fn RestoreClip(&self, clipped: bool) {
        if !clipped {
            return;
        }
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase: self.paint_phase,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            self.node,
        );
    }
}

// Source: text_decoration_painter.cc:137-147. Chromium returns black while a
// GraphicsContext shadow filter supplies the shadow color. Retained PaintOps
// flatten that filter color into the shadow DisplayItem, so `shadow_color`
// is the output-equivalent representation of the same phase decision.
fn LineColorForPhase(originating_color: Color, shadow_phase: bool, text_clip: bool) -> Color {
    if shadow_phase || text_clip {
        return Color {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
            alpha: 1.0,
        };
    }
    originating_color
}

// Source: text_decoration_info.cc:119-146,658-681 over the applied
// decoration's `Thickness()`. The source UsedFont has already resolved its
// text-fit scaling into `used_font_size` and `from_font_thickness`.
pub fn ResolveDecorationThickness(
    thickness: &TextDecorationThickness,
    used_font_size: f64,
    from_font_thickness: Option<f64>,
    is_svg_text: bool,
) -> f64 {
    let resolved = if thickness.IsAuto() {
        used_font_size / 10.0
    } else if thickness.IsFromFont() {
        from_font_thickness.unwrap_or(used_font_size / 10.0)
    } else {
        f64::from(FloatValueForLength(thickness.Thickness(), used_font_size as f32).round())
    };
    if !resolved.is_finite() {
        panic!("text decoration geometry is invalid");
    }
    resolved.max(if is_svg_text { 0.0 } else { 1.0 })
}

fn TextPaintSize(node: PaintObject<'_, '_>) -> Size {
    let fragment = node
        .Fragment()
        .expect("paint tree node has a fragment");
    if let Some(svg) = fragment.SvgTextPaint() {
        return svg.untransformed_size;
    }
    fragment.ViewSize()
}

#[cfg(test)]
mod tests {
    use foundation::{LayoutUnit, PhysicalRect};
use ::style_values::{CSSValueID, TextDecorationThickness};
use foundation::{Length};
    use paint_input_types::layout_input::{Offset, PaintShadow};
    use paint_input_types::layout_input_types::Color;

    use super::{
        CurrentSpellingGrammarLineStyle, CurrentSpellingGrammarThickness, EffectiveTextShadows,
        FilterTextShadows, LineColorForPhase, LineRelativeRect, ResolveDecorationThickness,
        StrokeStyle, TextDecorationPainter,
    };

    #[test]
    fn effective_text_shadows_skip_transparent_and_reverse_paint_order() {
        let text_shadows = vec![
            PaintShadow {
                offset: Offset { x: 1.0, y: 2.0 },
                color: Color {
                    red: 1.0,
                    alpha: 1.0,
                    ..Default::default()
                },
                ..Default::default()
            },
            PaintShadow {
                offset: Offset { x: 3.0, y: 4.0 },
                color: Color::default(),
                ..Default::default()
            },
            PaintShadow {
                offset: Offset { x: 5.0, y: 6.0 },
                color: Color {
                    blue: 1.0,
                    alpha: 0.5,
                    ..Default::default()
                },
                ..Default::default()
            },
        ];
        let shadows = FilterTextShadows(text_shadows.into_iter());
        assert_eq!(shadows.len(), 2);
        assert_eq!(shadows[0].offset, Offset { x: 5.0, y: 6.0 });
        assert_eq!(shadows[1].offset, Offset { x: 1.0, y: 2.0 });
        assert!(EffectiveTextShadows(None, true).is_empty());
        assert!(EffectiveTextShadows(None, false).is_empty());
    }

    #[test]
    fn svg_selection_clip_expands_one_height_above_and_below() {
        let rect = LineRelativeRect::CreateFromLineBox(
            &PhysicalRect::from_units(
                LayoutUnit::from_signed(10),
                LayoutUnit::from_signed(20),
                LayoutUnit::from_signed(30),
                LayoutUnit::from_signed(8),
            ),
            true,
        );
        let expanded = TextDecorationPainter::ExpandRectForSVGDecorations(&rect);
        assert_eq!(expanded.x(), 10.0);
        assert_eq!(expanded.y(), 12.0);
        assert_eq!(expanded.width(), 30.0);
        assert_eq!(expanded.height(), 24.0);
    }

    #[test]
    fn line_color_phase_flattens_shadow_and_text_clip_colors() {
        let line = Color {
            red: 0.2,
            green: 0.3,
            blue: 0.4,
            alpha: 1.0,
        };
        assert_eq!(LineColorForPhase(line, false, false), line);
        assert_eq!(
            LineColorForPhase(line, true, false),
            Color {
                alpha: 1.0,
                ..Default::default()
            }
        );
        assert_eq!(
            LineColorForPhase(line, false, true),
            Color {
                red: 0.0,
                green: 0.0,
                blue: 0.0,
                alpha: 1.0,
            }
        );
    }

    #[test]
    fn decoration_thickness_keeps_auto_from_font_and_fixed_distinct() {
        let mut thickness = TextDecorationThickness::default();
        assert_eq!(ResolveDecorationThickness(&thickness, 60.0, Some(3.5), false), 6.0);
        thickness = TextDecorationThickness::from_keyword(CSSValueID::kFromFont);
        assert_eq!(ResolveDecorationThickness(&thickness, 60.0, Some(3.5), false), 3.5);
        assert_eq!(ResolveDecorationThickness(&thickness, 60.0, None, false), 6.0);
        thickness = TextDecorationThickness::new(&Length::Fixed(2.25));
        assert_eq!(ResolveDecorationThickness(&thickness, 60.0, Some(3.5), false), 2.0);
        thickness = TextDecorationThickness::new(&Length::Fixed(0.25));
        assert_eq!(ResolveDecorationThickness(&thickness, 60.0, Some(3.5), false), 1.0);
        assert_eq!(ResolveDecorationThickness(&thickness, 60.0, Some(3.5), true), 0.0);
        thickness = TextDecorationThickness::new(&Length::Percent(10.0));
        assert_eq!(ResolveDecorationThickness(&thickness, 60.0, Some(3.5), false), 6.0);
    }

    #[test]
    fn current_platform_spelling_marker_policy_is_reachable_from_recording() {
        let (style, antialias, wave) = CurrentSpellingGrammarLineStyle(2.0);
        #[cfg(target_vendor = "apple")]
        {
            assert_eq!(style, StrokeStyle::kDottedStroke);
            assert!(antialias);
            assert!(wave.is_none());
            assert_eq!(CurrentSpellingGrammarThickness(2.0), 4.0);
        }
        #[cfg(all(not(target_vendor = "apple"), not(target_os = "android")))]
        {
            assert_eq!(style, StrokeStyle::kWavyStroke);
            assert!(!antialias);
            assert!(wave.is_some());
            assert_eq!(CurrentSpellingGrammarThickness(2.0), 2.0);
        }
        #[cfg(target_os = "android")]
        {
            foundation::blink_features::SetAndroidSpellcheckNativeUiEnabled(false);
            assert_eq!(style, StrokeStyle::kWavyStroke);
            assert!(!antialias);
            assert!(wave.is_some());
            assert_eq!(CurrentSpellingGrammarThickness(2.0), 2.0);
            foundation::blink_features::SetAndroidSpellcheckNativeUiEnabled(true);
            let (style, antialias, wave) = CurrentSpellingGrammarLineStyle(2.0);
            assert_eq!(style, StrokeStyle::kSolidStroke);
            assert!(antialias);
            assert!(wave.is_none());
            assert_eq!(CurrentSpellingGrammarThickness(2.0), 5.0);
            foundation::blink_features::SetAndroidSpellcheckNativeUiEnabled(false);
        }
    }
}
