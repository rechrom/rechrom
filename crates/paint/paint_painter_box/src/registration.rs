//! Default implementation of the Box painter family.
#![allow(non_snake_case)]

use crate::box_fragment_painter::BoxFragmentPainter;
use crate::scrollable_area_painter::ScrollableAreaPainter;
use paint_painter_base::painter_registry::*;
use std::cell::RefCell;

pub struct BoxPainter;

impl IBoxPainter for BoxPainter {
    fn PaintBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        BoxFragmentPainter::PaintFragment(node, info)
    }
    fn PaintBoxFragmentAdmitted(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        BoxFragmentPainter::PaintFragmentAdmitted(node, info)
    }
    fn ShouldPaintBoxFragment(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool {
        BoxFragmentPainter::ShouldPaintFragment(node, info)
    }
    fn PaintBoxFragmentBeforeChildren(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        BoxFragmentPainter::PaintFragmentBeforeChildren(node, info)
    }
    fn PaintBoxFragmentAfterChildren(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        BoxFragmentPainter::PaintFragmentAfterChildren(node, info)
    }
    fn SuppressesFragmentItemChildren(&self, node: PaintObject<'_, '_>) -> bool {
        BoxFragmentPainter::SuppressesFragmentItemChildren(node)
    }
    fn ChildIntersectsCullRect(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) -> bool {
        BoxFragmentPainter::ChildIntersectsCullRect(node, info)
    }
    fn PaintSVGOutline(&self, node: PaintObject<'_, '_>, context: &RefCell<PaintContext<'_>>) {
        BoxFragmentPainter::PaintSVGOutline(node, context)
    }
    fn PaintOverflowControls(&self, node: PaintObject<'_, '_>, info: &PaintInfo<'_, '_>) {
        ScrollableAreaPainter::new(node, info.context).PaintOverflowControls(info)
    }
    fn PaintBoxCSSDecoration(
        &self,
        node: PaintObject<'_, '_>,
        info: &PaintInfo<'_, '_>,
        decoration_data: &BoxDecorationData,
    ) {
        BoxFragmentPainter::new(node, info.context).PaintCssBoxDecoration(info, decoration_data)
    }
    fn RecordRegionCaptureAndTrackedElementData(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
    ) {
        BoxFragmentPainter::new(node, context).RecordRegionCaptureAndTrackedElementData()
    }
    fn PaintBoxShadows(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        phase: PaintPhase,
        inset: bool,
    ) {
        BoxFragmentPainter::new(node, context).PaintBoxShadows(phase, inset)
    }
    fn PaintBoxBackground(
        &self,
        node: PaintObject<'_, '_>,
        info: &PaintInfo<'_, '_>,
        bleed_avoidance: BackgroundBleedAvoidance,
    ) {
        BoxFragmentPainter::new(node, info.context).PaintBackground(info, bleed_avoidance)
    }
    fn PaintBoxBorder(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        phase: PaintPhase,
        bleed_avoidance: BackgroundBleedAvoidance,
    ) {
        BoxFragmentPainter::new(node, context).PaintBorder(phase, bleed_avoidance)
    }
    fn PaintBoxMaskImages(
        &self,
        node: PaintObject<'_, '_>,
        context: &RefCell<PaintContext<'_>>,
        item_type: DisplayItemIdType,
        reference_rect: Option<PaintRect>,
    ) {
        BoxFragmentPainter::new(node, context).PaintMaskImages(item_type, reference_rect)
    }
}

pub fn Register(registry: &mut PainterRegistry) {
    registry.box_painter = Some(Box::new(BoxPainter));
}
