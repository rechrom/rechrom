//! Chromium text shaping and glyph-paint export of the fragment area.
//!
//! Included at the reciprocal source boundary so paint-time glyph creation,
//! text-combine projection, and list-marker payloads retain their source
//! inputs without losing package attribution.

#![allow(non_snake_case)]

use super::*;

struct GlyphExportContext {
    runs: *mut Vec<PaintGlyphRunBuilder>,
    writing_mode: WritingMode,
    current_font: *const SimpleFontData,
    current_rotation: CanvasRotationInVertical,
    optical_size: f64,
    baseline: f64,
    last_run: usize,
    last_glyph: usize,
    last_total_advance: f32,
    has_last_glyph: bool,
}

// Keep the mutable glyph buffer outside its final Arc while the text blob is
// being built. Chromium's SkTextBlobBuilder writes directly into its unique
// run buffer; performing Arc copy-on-write checks for every glyph adds work
// that does not exist in that source path.
struct PaintGlyphRunBuilder {
    run: PaintGlyphRun,
    glyphs: Vec<PaintGlyph>,
}

fn ExportGlyph(
    opaque: *mut c_void,
    character_index: u32,
    glyph: u16,
    glyph_offset: gfx::Vector2dF,
    total_advance: f32,
    is_horizontal: bool,
    canvas_rotation: CanvasRotationInVertical,
    font: *const SimpleFontData,
) {
    let context = unsafe { &mut *(opaque as *mut GlyphExportContext) };
    let runs = unsafe { &mut *context.runs };
    if context.has_last_glyph {
        runs[context.last_run].glyphs[context.last_glyph].advance =
            (total_advance - context.last_total_advance) as f64;
    }
    if runs.is_empty()
        || context.current_font != font
        || runs
            .last()
            .is_some_and(|builder| builder.run.horizontal != is_horizontal)
        || context.current_rotation != canvas_rotation
    {
        context.current_font = font;
        context.current_rotation = canvas_rotation;
        let font = unsafe { &*font };
        let platform = font.PlatformData();
        let raw_font = platform.RawFont();
        // Shaping may select a platform size different from the CSS computed size.
        let run_font_size = platform.size() as f64;
        let default_thickness = 1.0_f64.max(run_font_size / 16.0);
        let underline_position = -raw_font
            .Metric(FontMetric::kUnderlineOffset)
            .unwrap_or(-run_font_size / 10.0);
        let underline_thickness = raw_font
            .Metric(FontMetric::kUnderlineSize)
            .map(|thickness| thickness.abs());
        let strikeout_position = raw_font
            .Metric(FontMetric::kStrikeoutOffset)
            .unwrap_or(run_font_size * 0.3);
        let strikeout_thickness = raw_font
            .Metric(FontMetric::kStrikeoutSize)
            .unwrap_or(default_thickness)
            .abs();
        let mut variations = platform.ResourceVariations().to_vec();
        // The platform font selector can encode optical sizing in the source
        // typeface rather than in its explicit variation list. Paint records
        // must nevertheless retain the specified CSS optical size: raster is
        // allowed to scale the glyph to the zoomed/device size, but must not
        // silently select a different optical design at that later boundary.
        if raw_font.HasVariationAxis(OPTICAL_SIZE_TAG)
            && !variations
                .iter()
                .any(|variation| variation.tag == OPTICAL_SIZE_TAG)
        {
            variations.push(FontVariation {
                tag: OPTICAL_SIZE_TAG,
                value: context.optical_size as f32,
            });
        }
        runs.push(PaintGlyphRunBuilder {
            run: PaintGlyphRun {
                font_face_index: platform.ResourceFaceIndex(),
                font_variations: variations,
                font_size: run_font_size,
                ascent: font.GetFontMetrics().FloatAscent() as f64,
                // TextFragmentPainter establishes the origin from the primary font.
                baseline: context.baseline,
                underline_position,
                underline_thickness,
                strikeout_position,
                strikeout_thickness,
                horizontal: is_horizontal,
                rtl: false,
                synthetic_bold: platform.SyntheticBold(),
                synthetic_italic: platform.SyntheticItalic(),
                writing_mode: context.writing_mode,
                ..PaintGlyphRun::default()
            },
            glyphs: Vec::new(),
        });
    }
    let run = runs.last_mut().expect("glyph run");
    let mut vertical_baseline_x_offset = 0.0;
    if !is_horizontal && IsCanvasRotationInVerticalUpright(canvas_rotation) {
        let metrics = unsafe { &*font }.GetFontMetrics();
        vertical_baseline_x_offset =
            (metrics.FloatAscent() - metrics.FloatAscentFor(FontBaseline::kCentralBaseline)) as f64;
    }
    run.glyphs.push(PaintGlyph {
        id: glyph as u32,
        character_index,
        canvas_rotation: canvas_rotation as u8,
        offset: if is_horizontal {
            Offset {
                x: (total_advance + glyph_offset.x()) as f64,
                y: glyph_offset.y() as f64,
            }
        } else {
            Offset {
                x: glyph_offset.x() as f64 + vertical_baseline_x_offset,
                y: (total_advance + glyph_offset.y()) as f64,
            }
        },
        ..PaintGlyph::default()
    });
    context.last_glyph = run.glyphs.len() - 1;
    context.last_run = runs.len() - 1;
    context.last_total_advance = total_advance;
    context.has_last_glyph = true;
}

#[inline(never)]
pub(super) fn ExportShapeResult(
    shape: *const ShapeResultView,
    optical_size: f64,
    baseline: f64,
    writing_mode: WritingMode,
    runs: &mut Vec<PaintGlyphRun>,
) {
    if shape.is_null() {
        return;
    }
    let shape = unsafe { &*shape };
    let mut builders = Vec::new();
    let mut context = GlyphExportContext {
        runs: &mut builders,
        writing_mode,
        current_font: std::ptr::null(),
        current_rotation: CanvasRotationInVertical::kRegular,
        optical_size,
        baseline,
        last_run: 0,
        last_glyph: 0,
        last_total_advance: 0.0,
        has_last_glyph: false,
    };
    shape.ForEachGlyph(0.0, ExportGlyph, &mut context as *mut _ as *mut c_void);
    if context.has_last_glyph {
        builders[context.last_run].glyphs[context.last_glyph].advance =
            (shape.Width() - context.last_total_advance) as f64;
    }
    let rtl = shape.IsRtl();
    runs.reserve(builders.len());
    runs.extend(builders.into_iter().map(|builder| {
        let mut run = builder.run;
        run.rtl = rtl;
        run.glyphs = Arc::new(builder.glyphs);
        run
    }));
}

struct FirstGlyphFont {
    font: *const SimpleFontData,
    glyph: u16,
}

fn CaptureFirstGlyphFont(
    opaque: *mut c_void,
    _character_index: u32,
    glyph: u16,
    _glyph_offset: gfx::Vector2dF,
    _total_advance: f32,
    _is_horizontal: bool,
    _canvas_rotation: CanvasRotationInVertical,
    font: *const SimpleFontData,
) {
    let context = unsafe { &mut *(opaque as *mut FirstGlyphFont) };
    if context.font.is_null() {
        context.font = font;
        context.glyph = glyph;
    }
}

// text_combine_painter.cc:116-160. Combined text is treated as one U+FFFC-like
// glyph for emphasis positioning; Chromium shapes U+3042 to obtain that
// cluster's advance, then centers one emphasis glyph over it.
pub(super) fn ExportTextCombineEmphasis(
    style: &StyleComputedStyle,
) -> Option<TextCombineEmphasisPaintData> {
    use layout_style::style::computed_style_constants::LineLogicalSide;

    if style.GetTextEmphasisMark() == TextEmphasisMark::kNone {
        return None;
    }
    let mark_units = style.TextEmphasisMarkString().utf16_units()?;
    if mark_units.is_empty() {
        return None;
    }
    let font = unsafe { &*style.GetFont() };
    let primary = font.PrimaryFont();
    if primary.is_null() {
        return None;
    }

    let mark_text = BlinkString::from_utf16(&mark_units);
    let mark_shape =
        HarfBuzzShaper::new(mark_text).Shape(style.GetFont(), foundation::TextDirection::kLtr);
    let mark_view = ShapeResultView::CreateFromResult(mark_shape);
    if mark_view.is_null() {
        return None;
    }
    let mut glyph_font = FirstGlyphFont {
        font: std::ptr::null(),
        glyph: 0,
    };
    unsafe { &*mark_view }.ForEachGlyph(
        0.0,
        CaptureFirstGlyphFont,
        &mut glyph_font as *mut _ as *mut c_void,
    );
    if glyph_font.font.is_null() {
        return None;
    }

    let placeholder_text = BlinkString::from_utf16(&[0x3042]);
    let placeholder_shape = HarfBuzzShaper::new(placeholder_text)
        .Shape(style.GetFont(), foundation::TextDirection::kLtr);
    let placeholder_view = ShapeResultView::CreateFromResult(placeholder_shape);
    if placeholder_view.is_null() {
        return None;
    }

    let mut glyph_runs = Vec::new();
    let description = font.GetFontDescription();
    ExportShapeResult(
        mark_view,
        description.SpecifiedSize() as f64,
        0.0,
        WritingMode::kHorizontalTb,
        &mut glyph_runs,
    );
    let smoothing = match description.FontSmoothing() {
        FontSmoothingMode::kNoSmoothing => FontSmoothing::kNone,
        FontSmoothingMode::kAntialiased => FontSmoothing::kAntialiased,
        FontSmoothingMode::kSubpixelAntialiased => FontSmoothing::kSubpixelAntialiased,
        FontSmoothingMode::kAutoSmoothing => FontSmoothing::kAuto,
    };
    for run in &mut glyph_runs {
        run.font_smoothing = smoothing;
    }
    // FillTextEmphasisGlyphsNG centers the chosen emphasis glyph's platform
    // bounds, rather than the shaped mark run's aggregate ink bounds.
    let mark_bounds = unsafe { &*glyph_font.font }.BoundsForGlyph(glyph_font.glyph);
    let mut x = unsafe { &*placeholder_view }.Width() as f64 / 2.0
        - f64::from(mark_bounds.x() + mark_bounds.width() / 2.0);
    // TextEmphasisLetterSpacing is enabled in the Chromium revision this
    // translation targets; the runtime feature accessor has not otherwise
    // crossed the foundation boundary.
    x -= f64::from(description.LetterSpacing()) / 2.0;
    let base_metrics = unsafe { &*primary }.GetFontMetrics();
    let mark_metrics = unsafe { &*glyph_font.font }.GetFontMetrics();
    let emphasis_offset = if style.GetTextEmphasisLineLogicalSide() == LineLogicalSide::kOver {
        let offset = -base_metrics.FixedAscent(FontBaseline::kAlphabeticBaseline)
            - mark_metrics.FixedDescent(FontBaseline::kAlphabeticBaseline);
        offset.Floor() as f64
    } else {
        let offset = base_metrics.FixedDescent(FontBaseline::kAlphabeticBaseline)
            + mark_metrics.FixedAscent(FontBaseline::kAlphabeticBaseline);
        offset.Ceil() as f64
    };
    Some(TextCombineEmphasisPaintData {
        glyph_runs,
        origin: Offset {
            x,
            y: base_metrics
                .FixedAscent(FontBaseline::kAlphabeticBaseline)
                .ToDouble()
                + emphasis_offset,
        },
        color: layout_style_paint::style_paint_values::TextEmphasisColor(style),
    })
}

// text_fragment_painter.cc:520-525. Text-combine can reshape with a
// compressed Font that is owned by its anonymous LayoutTextCombine parent.
// Keep the paint origin's primary-font metrics tied to that same instance;
// the FragmentItem style font is only the fallback when compression was not
// selected.
fn TextCombineForItem(item: &FragmentItem) -> *mut LayoutTextCombine {
    let object = item.GetLayoutObject();
    if object.is_null() {
        return std::ptr::null_mut();
    }
    DynamicTo::<LayoutTextCombine>(unsafe { &*object }.Parent())
}

fn TextPaintFont(item: &FragmentItem) -> &Font {
    let text_combine = TextCombineForItem(item);
    if !text_combine.is_null() {
        let compressed = unsafe { &*text_combine }.CompressedFont();
        if !compressed.is_null() {
            return unsafe { &*compressed };
        }
    }
    item.ScaledFont()
}

fn ResolveTextPaintBaseline(item: &FragmentItem) -> f64 {
    let paint_font = TextPaintFont(item);
    let primary_font = paint_font.PrimaryFont();
    let text_combine = TextCombineForItem(item);
    if !text_combine.is_null() {
        // layout_text_combine.cc:178-186. Combined horizontal text paints in
        // a vertical line box. Its origin is based on the anonymous wrapper's
        // uncompressed font and half internal-leading adjustment, even when
        // shaping selected a compressed font instance.
        let wrapper_font_ptr = unsafe { &*text_combine }.StyleRef().GetFont();
        let wrapper_font = unsafe { &*wrapper_font_ptr };
        let wrapper_data = wrapper_font.PrimaryFont();
        if wrapper_data.is_null() {
            return 0.0;
        }
        let wrapper_data = unsafe { &*wrapper_data };
        return Number(LayoutUnit::from_f32(
            wrapper_data
                .GetFontMetrics()
                .FixedAscent(FontBaseline::kAlphabeticBaseline)
                .ToFloat()
                - wrapper_data.InternalLeading() / 2.0,
        ));
    }
    if primary_font.is_null() {
        return 0.0;
    }
    let ascent = unsafe { &*primary_font }
        .GetFontMetrics()
        .FixedAscent(FontBaseline::kAlphabeticBaseline);
    if { static ENV_SWITCH: std::sync::OnceLock<bool> = std::sync::OnceLock::new(); *ENV_SWITCH.get_or_init(|| std::env::var_os("RECHROM_TRACE_FONT_BINDING").is_some()) } {
        let data = unsafe { &*primary_font };
        let family = data.PlatformData().RawFont().FamilyName();
        if family.contains("Mona") {
            let metrics = data.GetFontMetrics();
            eprintln!(
                "FONT_PAINT_METRICS family={family:?} size={} float_ascent={} fixed_ascent={} float_descent={} fixed_descent={} line_spacing={} internal_leading={}",
                data.PlatformData().size(),
                metrics.FloatAscent(),
                metrics.FixedAscent(FontBaseline::kAlphabeticBaseline).ToFloat(),
                metrics.FloatDescent(),
                metrics.FixedDescent(FontBaseline::kAlphabeticBaseline).ToFloat(),
                metrics.FloatLineSpacing(),
                data.InternalLeading(),
            );
        }
    }
    // text_fragment_painter.cc:531-540. Chromium uses the integer ascent in
    // its zoom-for-DSF layout coordinates. This CSS-coordinate translation
    // uses the already device-rounded, dezoomed FixedAscent equivalent;
    // `text-fit` is the one HTML branch that scales it further.
    let text_fit_scale = if item.IsSvgText() {
        1.0
    } else {
        item.GetTextFitScale()
    };
    if text_fit_scale == 1.0 {
        ascent.ToDouble()
    } else {
        ascent.ToDouble() * f64::from(text_fit_scale)
    }
}

/// Build the immutable glyph payload at Paint recording time. Chromium keeps
/// ShapeResult beside FragmentItem and creates its text blob only when the
/// drawing item is actually recorded; Layout publication never serializes all
/// glyphs. This helper remains crate-private because it needs Layout's source
/// font resolver, while callers reach it only through PaintFragmentCursor.
#[inline(never)]
pub(crate) fn BuildPaintGlyphRuns(
    item: &FragmentItem,
    writing_mode: WritingMode,
) -> Arc<Vec<PaintGlyphRun>> {
    if !item.IsText() {
        return Arc::new(Vec::new());
    }
    let paint_font = TextPaintFont(item);
    let font_description = paint_font.GetFontDescription();
    let optical_size = font_description.SpecifiedSize() as f64;
    let mut glyph_runs = Vec::new();
    ExportShapeResult(
        item.TextShapeResult(),
        optical_size,
        ResolveTextPaintBaseline(item),
        writing_mode,
        &mut glyph_runs,
    );
    let smoothing = match item.Style().GetFontDescription().FontSmoothing() {
        FontSmoothingMode::kNoSmoothing => FontSmoothing::kNone,
        FontSmoothingMode::kAntialiased => FontSmoothing::kAntialiased,
        FontSmoothingMode::kSubpixelAntialiased => FontSmoothing::kSubpixelAntialiased,
        FontSmoothingMode::kAutoSmoothing => FontSmoothing::kAuto,
    };
    for run in &mut glyph_runs {
        run.font_smoothing = smoothing;
    }
    Arc::new(glyph_runs)
}

pub(crate) fn ExportTextPaintBaseline(item: &FragmentItem) -> Option<f64> {
    item.IsText().then(|| ResolveTextPaintBaseline(item))
}

/// Text-item paint facts read from the FragmentItem as Chromium's
/// TextFragmentPainter reads them (stage 3 of the borrowed-view boundary):
/// (is_ellipsis, text_fit_scale, list_marker_symbol, list_marker_inside,
/// text_combine_inline_offset). `None` for items that are not text.
pub(crate) fn LiveTextItemFacts(
    item: &FragmentItem,
) -> Option<(bool, f64, Option<crate::internal::layout_input::ListStyleType>, bool, f64)> {
    if !matches!(item.Type(), ItemType::kText | ItemType::kGeneratedText) {
        return None;
    }
    let text_fit_scale = if item.IsSvgText() {
        1.0
    } else {
        f64::from(item.GetTextFitScale())
    };
    let mut list_marker_symbol = None;
    let mut list_marker_inside = false;
    if item.IsSymbolMarker() {
        let mut object = item.GetLayoutObject();
        while !object.is_null() {
            let layout_object = unsafe { &*object };
            if layout_object.IsLayoutInsideListMarker() {
                list_marker_inside = true;
            }
            // The list item owning the marker; its element and LayoutObject
            // share one ComputedStyle owner.
            if layout_object.IsListItem() {
                list_marker_symbol = Some(crate::style_projection::ReadListStyleType(
                    layout_object.StyleRef(),
                ));
                break;
            }
            object = layout_object.Parent();
        }
    }
    let mut text_combine_inline_offset = 0.0;
    let text_combine = TextCombineForItem(item);
    if let Some(text_combine) = unsafe { text_combine.as_ref() } {
        if let Some(scale_x) = text_combine.ScaleXForInline() {
            text_combine_inline_offset =
                Number(LayoutUnit::from_f32(text_combine.ComputeInlineSpacing() / scale_x));
        }
    }
    Some((
        item.IsEllipsis(),
        text_fit_scale,
        list_marker_symbol,
        list_marker_inside,
        text_combine_inline_offset,
    ))
}

/// The line item containing the text item at `index`: InlineCursor::
/// MoveToContainingLine walks back to the previous line box
/// (layoutng_fragment_tree/inline_cursor.cc:554-562).
fn ContainingLineItem(items: &[FragmentItem], index: usize) -> Option<&FragmentItem> {
    items[..index.min(items.len())]
        .iter()
        .rev()
        .find(|item| item.Type() == ItemType::kLine)
}

/// The item whose offset TextFragmentPainter receives as `parent_offset` for
/// the text item at `index`. BoxFragmentPainter::PaintLineBoxes passes the
/// line's offset (box_fragment_painter.cc:1939-1946); a non-culled inline box
/// paints its descendants through InlineBoxFragmentPainter's
/// BoxFragmentPainter, which passes the box item's own offset
/// (box_fragment_painter.cc:910-922 with inline_box_fragment_painter.cc:
/// 61-93); culled inline boxes and nested ruby lines pass the given offset
/// through unchanged (box_fragment_painter.cc:1861-1867, 2113-2119). So it is
/// the nearest non-culled inline box ancestor of the text, else its
/// outermost line. FragmentItem::DescendantsCount counts the item itself.
fn TextPaintParentItem(items: &[FragmentItem], index: usize) -> Option<&FragmentItem> {
    let mut line = None;
    for ancestor in (0..index.min(items.len())).rev() {
        let candidate = &items[ancestor];
        if ancestor + candidate.DescendantsCount() as usize <= index {
            continue;
        }
        match candidate.Type() {
            ItemType::kBox if !candidate.BoxFragment().is_null() && candidate.IsInlineBox() => {
                return Some(candidate);
            }
            ItemType::kLine => line = Some(candidate),
            _ => {}
        }
    }
    line
}

/// A text item's containing line geometry as TextFragmentPainter reads it
/// from its InlineCursor (core/paint/text_fragment_painter.cc:69-103,
/// ComputeBoxRect's `parent_offset`): the top of the item passed as
/// `parent_offset` (TextPaintParentItem) relative to the item, and the line
/// height. `None` for items that are not text or outside a line.
pub(crate) fn LiveTextLineGeometry(
    items: &crate::fragment_items::FragmentItems,
    index: usize,
) -> Option<(f64, f64)> {
    let span = items.Items();
    let item = span.get(index)?;
    if !matches!(item.Type(), ItemType::kText | ItemType::kGeneratedText) {
        return None;
    }
    let line = ContainingLineItem(span, index)?;
    let parent = TextPaintParentItem(span, index).unwrap_or(line);
    Some((
        Number(parent.OffsetInContainerFragment().top - item.RectInContainerFragment().offset.top),
        Number(line.Size().height),
    ))
}

/// The line-top snap of ComputeBoxRect (core/paint/text_fragment_painter.cc:
/// 69-103): `LayoutUnit((paint_offset.top + parent_offset.top).Round())`
/// minus the unrounded line top, where `paint_offset` is the containing box
/// fragment's FragmentData::PaintOffset() and `parent_offset` its line's
/// offset in that container. `container` owns `items`.
pub(crate) fn LiveTextLineSnapDelta(
    container: &PhysicalBoxFragment,
    items: &crate::fragment_items::FragmentItems,
    index: usize,
) -> Option<f64> {
    let span = items.Items();
    let item = span.get(index)?;
    if !matches!(item.Type(), ItemType::kText | ItemType::kGeneratedText) {
        return None;
    }
    let line = ContainingLineItem(span, index)?;
    let line = TextPaintParentItem(span, index).unwrap_or(line);
    let fragment_data = container.GetFragmentData();
    let paint_offset_top = if fragment_data.is_null() {
        LayoutUnit::default()
    } else {
        unsafe { &*fragment_data }.PaintOffset().top
    };
    let line_top = paint_offset_top + line.OffsetInContainerFragment().top;
    Some(Number(LayoutUnit::from_signed(line_top.Round()) - line_top))
}

/// The `::first-line` decoration rect of a line item in line-local
/// coordinates: LineBoxFragmentPainter (core/paint/
/// inline_box_fragment_painter.cc) paints the first-line background over the
/// first-line style's default-baseline font height, placed against the line
/// box metrics. `None` unless the line uses a distinct first-line style.
pub(crate) fn LiveFirstLineDecorationRect(item: &FragmentItem) -> Option<FragmentPaintRect> {
    if item.Type() != ItemType::kLine || !item.UsesFirstLineStyle() {
        return None;
    }
    let object = unsafe { item.GetLayoutObject().as_ref() }?;
    let line_style = object.FirstLineStyleRef();
    if std::ptr::eq(line_style, object.StyleRef()) {
        return None;
    }
    let line_box = item.LineBoxFragment();
    debug_assert!(!line_box.is_null());
    let line_metrics = unsafe { &*line_box }.Metrics();
    let text_metrics = line_style.GetFontHeightForDefaultBaseline();
    let size = item.RectInContainerFragment().size;
    let (width, height) = (Number(size.width), Number(size.height));
    Some(if line_style.IsHorizontalWritingMode() {
        FragmentPaintRect {
            offset: Offset {
                x: 0.0,
                y: Number(line_metrics.ascent - text_metrics.ascent),
            },
            size: Size {
                width,
                height: Number(text_metrics.LineHeight()),
            },
        }
    } else {
        FragmentPaintRect {
            offset: Offset {
                x: width - Number(line_metrics.ascent) - Number(text_metrics.descent),
                y: 0.0,
            },
            size: Size {
                width: Number(text_metrics.LineHeight()),
                height,
            },
        }
    })
}
