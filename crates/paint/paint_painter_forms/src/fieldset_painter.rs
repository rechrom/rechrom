#![allow(non_snake_case)]

// Painter family: forms. Names only its own family's modules, the
// painter base, paint_artifact, prepaint, layout and value roots; other
// families are reached through the PainterRegistry.

use std::cell::RefCell;

use layout::values::{BackgroundBleedAvoidance, BleedAvoidanceIsClipping};
use paint_input_types::paint_input::{BackgroundBox, PaintBlendMode};

use crate::box_decoration_data::BoxDecorationData;
use crate::paint_object::FragmentPaintOffset;
use crate::box_painter_base::BackgroundRadii;
use crate::contoured_border_geometry::UniformCornerRadius;
use crate::display_item_id::DisplayItemIdType;
use crate::paint_context::PaintContext;
use crate::paint_engine::{DisplayItem, DisplayItemType};
use crate::paint_info::PaintInfo;
use crate::paint_object::PaintObject;
use crate::PaintRect;

// Chromium: core/paint/fieldset_painter.h:19-35.
pub struct FieldsetPainter<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    context: &'c RefCell<PaintContext<'o>>,
}

impl<'n, 'f, 'c, 'o> FieldsetPainter<'n, 'f, 'c, 'o> {
    // Chromium: core/paint/fieldset_painter.h:23-24.
    pub fn new(node: PaintObject<'n, 'f>, context: &'c RefCell<PaintContext<'o>>) -> Self {
        Self { node, context }
    }

    // Chromium: core/paint/fieldset_painter.cc:25-71,81-84.
    pub fn DecorationRect(node: PaintObject<'_, '_>) -> PaintRect {
        let fragment = node
            .Fragment()
            .expect("paint tree node has a fragment");
        let mut rect = PaintRect {
            x: FragmentPaintOffset(node).x,
            y: FragmentPaintOffset(node).y,
            width: fragment.ViewSize().width,
            height: fragment.ViewSize().height,
        };
        // fieldset_painter.cc:79-84: CreateFieldsetPaintInfo() over the
        // painted fieldset fragment.
        let Some(fieldset) = node
            .SourceCursor()
            .and_then(|cursor| cursor.CreateFieldsetPaintInfo())
        else {
            return rect;
        };
        let outsets = &fieldset.border_outsets;
        rect.x += outsets.left;
        rect.y += outsets.top;
        rect.width = (rect.width - outsets.left - outsets.right).max(0.0);
        rect.height = (rect.height - outsets.top - outsets.bottom).max(0.0);
        let right = (rect.x + rect.width).round();
        let bottom = (rect.y + rect.height).round();
        rect.x = rect.x.round();
        rect.y = rect.y.round();
        rect.width = (right - rect.x).max(0.0);
        rect.height = (bottom - rect.y).max(0.0);
        rect
    }

    // Chromium: core/paint/fieldset_painter.h:25-27 and
    // core/paint/fieldset_painter.cc:75-151.
    //
    // Fieldset owns the complete decoration sequence because its legend
    // changes both the decoration box and the border clip. Keeping only the
    // clip here would leave the shadow/background/bleed ordering owned by the
    // generic box path, unlike Chromium.
    pub fn PaintBoxDecorationBackground(
        &self,
        paint_info: &PaintInfo<'c, 'o>,
        decoration_data: &BoxDecorationData,
    ) {
        debug_assert!(decoration_data.ShouldPaint());
        // The box decoration steps below are BoxPainterBase's (box family),
        // reached through the registry.
        let painters = self.context.borrow().Painters();
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        let phase = paint_info.phase;
        let bleed_avoidance = decoration_data.GetBackgroundBleedAvoidance(self.node, paint_info);

        if decoration_data.ShouldPaintShadow() {
            (painters.paint_box_shadows)(self.node, self.context, phase, false);
        }

        let clips_for_bleed = BleedAvoidanceIsClipping(bleed_avoidance);
        if clips_for_bleed {
            let border_radii = BackgroundRadii(self.node, BackgroundBox::kBorderBox, painters);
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
                    rect: self.node.PixelSnappedRect(&Self::DecorationRect(self.node)),
                    corner_radius: UniformCornerRadius(&border_radii),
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

        if decoration_data.ShouldPaintBackground() {
            (painters.paint_box_background)(self.node, paint_info, bleed_avoidance);
        }
        if decoration_data.ShouldPaintShadow() {
            (painters.paint_box_shadows)(self.node, self.context, phase, true);
        }
        if decoration_data.ShouldPaintBorder() {
            let clipped = self.BeginBorderClip(paint_info);
            (painters.paint_box_border)(self.node, self.context, phase, bleed_avoidance);
            if clipped {
                self.EndBorderClip(paint_info);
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

    // Chromium: core/paint/fieldset_painter.h:29 and
    // core/paint/fieldset_painter.cc:153-166. PrePaint has already resolved
    // mask layers against this contracted border box; pass the same reference
    // rect to mask-border painting so both mask sources share its geometry.
    pub fn PaintMask(
        &self,
        item_type: DisplayItemIdType,
    ) {
        // BoxPainterBase::PaintMaskImages (box family), through the registry.
        let paint_box_mask_images = self.context.borrow().Painters().paint_box_mask_images;
        paint_box_mask_images(self.node, self.context, item_type, Some(Self::DecorationRect(self.node)));
    }

    // Chromium: core/paint/fieldset_painter.cc:129-147.
    pub fn BeginBorderClip(&self, info: &PaintInfo<'c, 'o>) -> bool {
        let fragment = self
            .node
            .Fragment()
            .expect("paint tree node has a fragment");
        // fieldset_painter.cc:129: CreateFieldsetPaintInfo().
        let Some(data) = self
            .node
            .SourceCursor()
            .and_then(|cursor| cursor.CreateFieldsetPaintInfo())
        else {
            return false;
        };
        if !data.has_legend {
            return false;
        }
        if data.legend_cutout_size.width <= 0.0 || data.legend_cutout_size.height <= 0.0 {
            return false;
        }
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kSave,
                phase: info.phase,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            self.node,
        );
        let mut legend_cutout = PaintRect {
            x: FragmentPaintOffset(self.node).x + data.legend_cutout_offset.x,
            y: FragmentPaintOffset(self.node).y + data.legend_cutout_offset.y,
            width: data.legend_cutout_size.width,
            height: data.legend_cutout_size.height,
        };
        let snapped_right = (legend_cutout.x + legend_cutout.width + 0.5).floor();
        let snapped_bottom = (legend_cutout.y + legend_cutout.height + 0.5).floor();
        legend_cutout.x = (legend_cutout.x + 0.5).floor();
        legend_cutout.y = (legend_cutout.y + 0.5).floor();
        legend_cutout.width = (snapped_right - legend_cutout.x).max(0.0);
        legend_cutout.height = (snapped_bottom - legend_cutout.y).max(0.0);
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kClipOutRect,
                phase: info.phase,
                node_id: fragment.ViewNodeId(),
                rect: legend_cutout,
                ..Default::default()
            },
            self.node,
        );
        true
    }

    // Explicit recording counterpart of the scoped clip/layer restoration in
    // core/paint/fieldset_painter.cc:95-111,149-150.
    pub fn EndBorderClip(&self, info: &PaintInfo<'c, 'o>) {
        self.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase: info.phase,
                node_id: self
                    .node
                    .Fragment()
                    .expect("paint tree node has a fragment")
                    .ViewNodeId(),
                ..Default::default()
            },
            self.node,
        );
    }
}
