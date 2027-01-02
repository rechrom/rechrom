// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! StyleResolver::StyleForViewport and PropagateStyleToViewport.
//! The document commits the result and preserves an equal style's identity.
use super::*;

/// A synchronous view of the updated document. Element style resolution is
/// complete, including when there were no dirty elements on this update.
pub struct ViewportStyleRequest<'a> {
    document: &'a StyleDocument,
    media: &'a MediaValuesCachedData,
    color_scheme: ColorSchemeSettings,
}

impl<'a> ViewportStyleRequest<'a> {
    pub fn new(
        document: &'a StyleDocument,
        media: &'a MediaValuesCachedData,
        color_scheme: ColorSchemeSettings,
    ) -> Self {
        Self { document, media, color_scheme }
    }

    pub fn GetDocument(&self) -> &'a StyleDocument {
        self.document
    }

    pub fn Media(&self) -> &'a MediaValuesCachedData {
        self.media
    }

    /// The initial LayoutView style, before HTML and body propagation.
    pub fn InitialStyle(&self) -> ComputedStyleHandle {
        ViewportStyleForDocument(self.media, self.color_scheme)
    }

    pub(crate) fn Propagate(self) -> ComputedStyleHandle {
        let base = self.InitialStyle();
        PropagateStyleToViewport(self.document, self.media, StyleRef(&base))
    }
}

/// cpp: StyleResolver::StyleForViewport (style_resolver.cc:1315-1332). No
/// vision-deficiency filter owner exists, so ApplyVisionDeficiencyStyle adds
/// nothing.
pub fn ViewportStyleForDocument(
    media: &MediaValuesCachedData,
    color_scheme: ColorSchemeSettings,
) -> Persistent<ComputedStyle> {
    let initial = CreateInitialStyle(media);
    let mut builder = InitialStyleBuilderFor(
        media,
        color_scheme,
        StyleRef(&initial),
        &DocumentLocale(),
        media.layout_zoom_factor,
    );
    builder.SetViewportDefaults();
    TakeBuilderStyle(builder)
}

/// cpp: StyleResolver::ShouldStopBodyPropagation (style_resolver.cc:3429-3449)
/// over ComputedStyle::ShouldApplyAnyContainment(element, display_style,
/// effective_containment) (computed_style.h), which the source DCHECKs equal
/// to the LayoutObject's answer for <html> and <body>. `generates_box` is
/// `body_or_html.GetLayoutObject()` (the element's box decision this style
/// update made; LayoutObjectIsNeeded). ShouldUseContentDataForElement is not
/// modelled for the root or body (content on them replaces no box).
fn ShouldStopBodyPropagation(style: &ComputedStyle, generates_box: bool) -> bool {
    use layout_style::style::computed_style_constants::Containment;
    if !generates_box {
        return true;
    }
    let containment = style.EffectiveContainment();
    if containment & Containment::kContainsStyle.value() as u32 != 0 {
        return true;
    }
    let display = style.Display();
    if display == EDisplay::kInline {
        return false;
    }
    let table_type = style.IsDisplayTableType();
    if containment & Containment::kContainsSize.value() as u32 != 0
        && (!table_type || display == EDisplay::kTableCaption)
    {
        return true;
    }
    containment
        & (Containment::kContainsLayout.value() | Containment::kContainsPaint.value()) as u32
        != 0
        && (!table_type
            || matches!(
                display,
                EDisplay::kTable
                    | EDisplay::kInlineTable
                    | EDisplay::kTableCell
                    | EDisplay::kTableCaption
            ))
}

/// cpp: StyleResolver::PropagateStyleToViewport (style_resolver.cc:3451-3705),
/// which StyleEngine::UpdateStyleAndLayoutTree runs after the recalc
/// (style_engine.cc:4237) and which LayoutView::SetStyle receives. The
/// viewport style is StyleForViewport (`viewport_style`) with the document
/// element's and the first body's propagated values: writing mode and
/// direction, the canvas background (clip border-box, scroll attachment as
/// local), overflow (visible as auto, clip as hidden) and overflow-anchor,
/// overscroll-behavior, color, touch-action, scroll-behavior, color-scheme,
/// scrollbar gutter/width/color, forced-color-adjust and the scroll-snap
/// container values. Use counters and the ChromeClient overscroll
/// notification of the source are omitted; Rechrom's SetViewportStyle
/// compares the result, so the `changed` bookkeeping folds into that.
pub fn PropagateStyleToViewport(
    document: &StyleDocument,
    media: &MediaValuesCachedData,
    viewport_style: &ComputedStyle,
) -> Persistent<ComputedStyle> {
    use layout_style::css::style_color::StyleColor;
    use layout_style::style::computed_style_constants::{EFillAttachment, EFillBox};
    use layout_style::style::visited_dependent_color::{ColorLonghand, VisitedDependentColor};
    use style_values::EOverflowAnchor;

    // `document_element && document_element->GetLayoutObject() ?
    // document_element->GetComputedStyle() : nullptr`.
    let document_element = document.DocumentElement();
    let document_element_resolved = document_element.and_then(|element| {
        document
            .Query(element).style
            .filter(|resolved| resolved.generates_box)
    });
    let document_element_style = document_element_resolved
        .and_then(|resolved| unsafe { resolved.computed_style_owner.Get().as_ref() });
    let body_style = document.FirstBodyElement().and_then(|body| {
        let body_resolved = document.Query(body).style?;
        let body_style = unsafe { body_resolved.computed_style_owner.Get().as_ref() }?;
        let root_resolved = document.Query(document_element?).style?;
        let root_style = unsafe { root_resolved.computed_style_owner.Get().as_ref() }?;
        (!ShouldStopBodyPropagation(root_style, root_resolved.generates_box)
            && !ShouldStopBodyPropagation(body_style, body_resolved.generates_box))
        .then_some(body_style)
    });

    let mut builder = ComputedStyleBuilder::from_style(viewport_style);

    // Writing mode and direction.
    let direction_style = body_style.or(document_element_style);
    // Without a source the StyleForViewport initial values (horizontal-tb,
    // ltr) stay.
    builder.SetWritingMode(direction_style.map_or(viewport_style.GetWritingMode(), |style| {
        style.GetWritingMode()
    }));
    builder.SetDirection(direction_style.map_or(TextDirection::kLtr, |style| style.Direction()));

    // Background.
    let mut background_style = document_element_style;
    if let (Some(body), Some(root)) = (body_style, document_element_style) {
        // <html> with no background steals its first <body>'s
        // (LayoutBoxModelObject::BackgroundTransfersToView).
        if !root.HasBackground() {
            background_style = Some(body);
        }
    }
    if let Some(background_style) = background_style {
        // CSS image animation does not propagate from the body.
        if let Some(root) = document_element_style {
            if root.ImageAnimation() != foundation::ImageAnimationEnum::kNormal {
                builder.SetImageAnimation(root.ImageAnimation());
            }
        }
        let background_color = VisitedDependentColor(
            background_style,
            ColorLonghand::kBackgroundColor,
            None,
        );
        let mut background_layers = background_style.BackgroundLayers().clone();
        let mut layer: *mut layout_style::style::fill_layer::FillLayer = &mut background_layers;
        while let Some(current) = unsafe { layer.as_mut() } {
            // The root background always paints the whole canvas.
            current.SetClip(EFillBox::kBorder);
            // The root element does not scroll; positioning against it is
            // positioning against the viewport's scrolled box.
            if current.Attachment() == EFillAttachment::kScroll {
                current.SetAttachment(EFillAttachment::kLocal);
            }
            layer = current.NextMut();
        }
        builder.SetBackgroundColor(&StyleColor::from_color(background_color));
        *builder.AccessBackgroundLayers() = background_layers;
        builder.SetImageRendering(background_style.ImageRendering());
    }
    // In forced colors mode the internal forced background color propagates
    // from the root element (csswg-drafts#6307).
    if media.forced_colors == ForcedColors::kActive {
        let color = document_element_style.map_or(foundation::Color::kTransparent, |style| {
            style
                .InternalForcedBackgroundColor()
                .Resolve(style.GetCurrentColor(None), style.UsedColorScheme(), None)
        });
        builder.SetInternalForcedBackgroundColor(&StyleColor::from_color(color));
    }

    // Overflow.
    let mut overflow_style = document_element_style;
    if let (Some(body), Some(root)) = (body_style, document_element_style) {
        if root.IsOverflowVisibleAlongBothAxes() {
            overflow_style = Some(body);
        }
    }
    // PropagateOverscrollBehaviorFromRoot is stable at the pinned revision.
    let overscroll_behavior_style = document_element_style;
    // Without a source the initial kAuto of StyleForViewport stays.
    builder.SetOverscrollBehaviorX(overscroll_behavior_style.map_or(
        viewport_style.OverscrollBehaviorX(),
        |style| style.OverscrollBehaviorX(),
    ));
    builder.SetOverscrollBehaviorY(overscroll_behavior_style.map_or(
        viewport_style.OverscrollBehaviorY(),
        |style| style.OverscrollBehaviorY(),
    ));
    let mut overflow_x = EOverflow::kAuto;
    let mut overflow_y = EOverflow::kAuto;
    // StyleForViewport's initial overflow-anchor is auto.
    let mut overflow_anchor = viewport_style.OverflowAnchor();
    if let Some(style) = overflow_style {
        // Visible overflow on the viewport is treated as auto, clip as hidden.
        let viewport_overflow = |overflow: EOverflow| match overflow {
            EOverflow::kVisible => EOverflow::kAuto,
            EOverflow::kClip => EOverflow::kHidden,
            other => other,
        };
        overflow_x = viewport_overflow(style.OverflowX());
        overflow_y = viewport_overflow(style.OverflowY());
        overflow_anchor = match style.OverflowAnchor() {
            EOverflowAnchor::kVisible => EOverflowAnchor::kAuto,
            other => other,
        };
    }
    builder.SetOverflowX(overflow_x);
    builder.SetOverflowY(overflow_y);
    builder.SetOverflowAnchor(overflow_anchor);

    // Color.
    if let Some(style) = document_element_style {
        builder.SetColor(&StyleColor::from_color(VisitedDependentColor(
            style,
            ColorLonghand::kColor,
            None,
        )));
    }

    // Misc.
    if let Some(style) = document_element_style {
        builder.SetEffectiveTouchAction(style.EffectiveTouchAction());
        builder.SetScrollBehavior(style.GetScrollBehavior());
        builder.SetDarkColorScheme(style.DarkColorScheme());
        builder.SetColorSchemeForced(style.ColorSchemeForced());
        builder.SetScrollbarGutter(style.ScrollbarGutter());
        builder.SetScrollbarWidth(style.ScrollbarWidth());
        builder.SetScrollbarColor(foundation::Member::from_ptr(style.ScrollbarColor()));
        builder.SetForcedColorAdjust(style.ForcedColorAdjust());
        builder.SetColorSchemeFlagsIsNormal(style.ColorSchemeFlagsIsNormal());
        // PropagateScrollSnapStyleToViewport (style_resolver.cc:3406-3425).
        builder.SetScrollSnapType(style.GetScrollSnapType());
        builder.SetScrollPaddingTop(style.ScrollPaddingTop());
        builder.SetScrollPaddingRight(style.ScrollPaddingRight());
        builder.SetScrollPaddingBottom(style.ScrollPaddingBottom());
        builder.SetScrollPaddingLeft(style.ScrollPaddingLeft());
    }

    // Blink style_resolver.cc:3698. Propagate the description before Layout
    // binds a face, just as for the initial document style.
    let orientation = builder.ComputeFontOrientation();
    if builder.GetFontDescription().Orientation() != orientation {
        let mut description = builder.GetFontDescription().clone();
        description.SetOrientation(orientation);
        builder.StageFontDescription(description);
    }
    TakeBuilderStyle(builder)
}
