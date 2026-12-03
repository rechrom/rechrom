#![allow(non_snake_case)]

use layout::values::BackgroundBleedAvoidance;
use paint_input_types::layout_input::BorderLineStyle;
use layout_style::style::appearance::AppearanceValue;

use crate::box_painter_base::BackgroundRadii;
use layout_style_paint::visited_dependent_color::{ColorLonghand, VisitedDependentColorFast};
use prepaint::contoured_border_geometry::IncludedBorderEdges;
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use paint_input_types::layout_input::Offset;
use paint_input_types::paint_input::BackgroundBox;
// Chromium: core/paint/box_decoration_data.h:21-173 and
// core/paint/box_decoration_data.cc:11-70.
//
// Shared by the box, inline and forms painter families (BoxFragmentPainter,
// InlineBoxFragmentPainter, FieldsetPainter), so it lives in the painter base.
// Keep the decision object in Paint. Layout exports the immutable facts
// it needs, while the painter consumes only these resolved decisions.
#[derive(Clone, Copy, Debug)]
pub struct BoxDecorationData {
    has_appearance: bool,
    should_paint_background: bool,
    should_paint_border: bool,
    should_paint_shadow: bool,
    should_paint_gap_decorations: bool,
    // The background and border decisions ComputeBleedAvoidance reads: the
    // constructed ones, kept by BackgroundOnly / BorderOnly / WithoutBorder;
    // WithoutBackground clears the background one, whose bleed avoidance is
    // then kBackgroundBleedNone.
    bleed_should_paint_background: bool,
    bleed_should_paint_border: bool,
}

impl BoxDecorationData {
    pub fn new(node: PaintObject<'_, '_>, paint_info: &PaintInfo<'_, '_>) -> Self {
        let fragment = node
            .Fragment()
            .expect("box decoration requires a fragment");
        // The painted fragment's live style (BoxDecorationData takes
        // `const ComputedStyle& style`, box_decoration_data.h:24-41).
        let style = node.Style();
        let has_appearance = fragment.paint.FormControl().is_some_and(|control| {
            !matches!(
                control.appearance,
                AppearanceValue::kNone | AppearanceValue::kAuto
            )
        });
        // ComputedStyle::HasBackground(): the visited-dependent
        // background-color is not fully transparent, or a layer has an image.
        let has_background = fragment.paint.HasBackground()
            || fragment.IsPageBorderBox()
            || VisitedDependentColorFast(style, ColorLonghand::kBackgroundColor).Alpha() > 0.0
            || style.HasBackgroundImage()
            || (paint_info.ShouldOmitCompositingInfo() && style.HasBackdropFilter());
        let should_paint_background = has_background
            && !fragment.paint.BackgroundTransfersToView()
            && !paint_info.ShouldSkipBackground();
        let border = IncludedBorderEdges(fragment);
        let widths = [border.top, border.right, border.bottom, border.left];
        let has_non_collapsed_border_decoration = !fragment.ViewHasCollapsedBorders()
            && (!style.BorderImage().GetImage().is_null()
                || widths.iter().enumerate().any(|(edge, width)| {
                    *width > 0.0
                        && !matches!(
                            fragment.paint.BorderStyles()[edge],
                            BorderLineStyle::kNone | BorderLineStyle::kHidden
                        )
                }));
        let should_paint_border = !paint_info.IsPaintingBackgroundInContentsSpace()
            && has_non_collapsed_border_decoration;
        // `style.BoxShadow()` (box_decoration_data.h:149-151).
        let should_paint_shadow = !paint_info.IsPaintingBackgroundInContentsSpace()
            && unsafe { style.BoxShadow().as_ref() }
                .is_some_and(|shadows| !shadows.Shadows().is_empty());

        let should_paint_gap_decorations =
            fragment.ViewGapRules().is_some() && !paint_info.ShouldSkipGapDecorations();

        // Chromium resolves the bleed avoidance lazily, at the first
        // GetBackgroundBleedAvoidance() (box_decoration_data.h:68-72,172), so
        // a box whose decoration drawing is cached never resolves its radii
        // or border image.
        Self {
            has_appearance,
            should_paint_background,
            should_paint_border,
            should_paint_shadow,
            should_paint_gap_decorations,
            bleed_should_paint_background: should_paint_background,
            bleed_should_paint_border: should_paint_border,
        }
    }

    pub fn BackgroundOnly(self) -> Self {
        debug_assert!(self.should_paint_background);
        Self {
            has_appearance: false,
            should_paint_background: true,
            should_paint_border: false,
            should_paint_shadow: false,
            should_paint_gap_decorations: false,
            ..self
        }
    }

    pub fn BorderOnly(self) -> Self {
        debug_assert!(self.should_paint_border);
        Self {
            has_appearance: false,
            should_paint_background: false,
            should_paint_border: true,
            should_paint_shadow: false,
            should_paint_gap_decorations: false,
            ..self
        }
    }

    pub fn WithoutBackground(self) -> Self {
        Self {
            should_paint_background: false,
            bleed_should_paint_background: false,
            ..self
        }
    }

    pub fn WithoutBorder(self) -> Self {
        Self {
            should_paint_border: false,
            ..self
        }
    }

    pub fn HasAppearance(self) -> bool {
        self.has_appearance
    }

    pub fn ShouldPaintBackground(self) -> bool {
        self.should_paint_background
    }

    pub fn ShouldPaintBorder(self) -> bool {
        self.should_paint_border
    }

    pub fn ShouldPaintShadow(self) -> bool {
        self.should_paint_shadow
    }

    pub fn ShouldPaintGapDecorations(self) -> bool {
        self.should_paint_gap_decorations
    }

    pub fn ShouldPaint(self) -> bool {
        self.HasAppearance()
            || self.ShouldPaintBackground()
            || self.ShouldPaintBorder()
            || self.ShouldPaintShadow()
            || self.ShouldPaintGapDecorations()
    }

    // Chromium: box_decoration_data.h:68-72. Every painter reads it once per
    // recorded decoration, from the node and PaintInfo the decision was
    // built from, so it is resolved at that read.
    pub fn GetBackgroundBleedAvoidance(
        self,
        node: PaintObject<'_, '_>,
        paint_info: &PaintInfo<'_, '_>,
    ) -> BackgroundBleedAvoidance {
        self.ComputeBleedAvoidance(node, paint_info)
    }

    fn BorderObscuresBackgroundEdge(self, node: PaintObject<'_, '_>) -> bool {
        let fragment = node
            .Fragment()
            .expect("box decoration requires a fragment");
        // BoxBorderPainter's edges resolve each side's visited-dependent
        // border color (BorderEdge::ObscuresBackgroundEdge).
        let style = node.Style();
        let colors = [
            ColorLonghand::kBorderTopColor,
            ColorLonghand::kBorderRightColor,
            ColorLonghand::kBorderBottomColor,
            ColorLonghand::kBorderLeftColor,
        ];
        let border = IncludedBorderEdges(fragment);
        let widths = [border.top, border.right, border.bottom, border.left];
        widths.iter().enumerate().all(|(edge, width)| {
            *width > 0.0
                && VisitedDependentColorFast(style, colors[edge]).Alpha() >= 1.0
                && !matches!(
                    fragment.paint.BorderStyles()[edge],
                    BorderLineStyle::kNone
                        | BorderLineStyle::kHidden
                        | BorderLineStyle::kDotted
                        | BorderLineStyle::kDashed
                )
        })
    }

    fn ComputeBleedAvoidance(
        self,
        node: PaintObject<'_, '_>,
        paint_info: &PaintInfo<'_, '_>,
    ) -> BackgroundBleedAvoidance {
        use BackgroundBleedAvoidance::*;

        if !self.bleed_should_paint_background
            || paint_info.IsPaintingBackgroundInContentsSpace()
            || node.is_root()
        {
            return kBackgroundBleedNone;
        }

        let fragment = node
            .Fragment()
            .expect("box decoration requires a fragment");
        let style = node.Style();
        let border_image =
            fragment.BorderImage(node.DocumentResources().map(|resources| &**resources));
        let has_border_image = border_image.is_some();
        let has_border_radius =
            BackgroundRadii(node, BackgroundBox::kBorderBox, paint_info.Painters()).HasRadius();

        if !self.bleed_should_paint_border || !has_border_radius || has_border_image {
            if let Some(border_image) = border_image.as_ref() {
                if has_border_radius
                    || border_image.outsets.top != 0.0
                    || border_image.outsets.right != 0.0
                    || border_image.outsets.bottom != 0.0
                    || border_image.outsets.left != 0.0
                {
                    return kBackgroundBleedNone;
                }
            }
            if fragment.paint.BackgroundShouldAlwaysBeClipped() {
                return kBackgroundBleedClipOnly;
            }
            // box_decoration_data.cc:52-60 over the live top FillLayer.
            if has_border_radius && style.HasBackgroundImage() {
                let fill_layer = style.BackgroundLayers();
                if (VisitedDependentColorFast(style, ColorLonghand::kBackgroundColor).Alpha()
                    > 0.0
                    || !fill_layer.Next().is_null())
                    && !fill_layer.ImageOccludesNextLayers(style)
                {
                    return kBackgroundBleedClipLayer;
                }
            }
            return kBackgroundBleedNone;
        }

        if self.BorderObscuresBackgroundEdge(node) {
            kBackgroundBleedShrinkBackground
        } else {
            kBackgroundBleedClipLayer
        }
    }
}
