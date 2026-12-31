//! Object and box-contents paint state shared by fragment painters and the
//! layer walk.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/core/paint/scoped_paint_state.cc:130-164`.

use std::sync::Arc;

use layout::result::FragmentPaintData;
use layout::values::NodeKind;
use paint_input_types::layout_input::Offset;
use paint_artifact::geometry_mapper::SourceToDestinationRect;
use paint_artifact::geometry_mapper::TranslationTransform;
use paint_artifact::paint_property_tree::PaintPropertyRole;
use paint_artifact::{CullRect, PaintPhase, PaintRect, PaintResult};
use crate::paint_object::PaintObject;

use crate::display_item_id::DisplayItemIdType;
use crate::paint_context::{
    ContentsTransform, HasOwnPropertyRole, LocalBorderBoxProperties, ObjectPaintChunkProperties,
    PaintOffsetTranslation,
};
use crate::paint_info::PaintInfo;
use crate::paint_context::PaintContext;
use paint_artifact::ScopedPaintChunkProperties;
use prepaint::object_paint_properties::ObjectPaintProperties;
use crate::{DisplayItem, DisplayItemType};

/// The transform slots the builder creates for an object's own transform
/// scope (UpdatePaintOffsetTranslation, UpdateStickyTranslation,
/// UpdateElementCanvasTransform, UpdateTransform and its individual-transform
/// siblings, and Rechrom's SVG local / text-combine slots).
fn HasOwnTransformScope(properties: &ObjectPaintProperties) -> bool {
    properties.PaintOffsetTranslation().is_some()
        || properties.StickyTranslation().is_some()
        || properties.ElementCanvasTransform().is_some()
        || properties.TextCombineTransform().is_some()
        || properties.HasCSSTransformPropertyNode()
        || properties.SvgLocalTransform().is_some()
}

/// Source: scoped_paint_state.cc:42-111. Whether the object owns a
/// transform-scope slot (HasOwnTransformScope), an Effect or a Filter:
/// whether ScopedPaintState may install the object's own chunk properties
/// (fixtures without FragmentData keep the PrePaint copies).
pub fn OwnsTransformOrEffect(node: PaintObject<'_, '_>) -> bool {
    match node.FragmentData() {
        Some(data) => data.PaintProperties().is_some_and(|properties| {
            HasOwnTransformScope(properties)
                || properties.Effect().is_some()
                || properties.Filter().is_some()
        }),
        None => node.applies_transform() || node.applies_effect(),
    }
}

fn IsSvgLayoutChild(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::kSvgGroup
            | NodeKind::kSvgHiddenContainer
            | NodeKind::kSvgResourceClipper
            | NodeKind::kSvgResourceMasker
            | NodeKind::kSvgResourceGradient
            | NodeKind::kSvgResourcePattern
            | NodeKind::kSvgResourceFilter
            | NodeKind::kSvgResourceMarker
            | NodeKind::kSvgForeignObject
            | NodeKind::kSvgText
            | NodeKind::kSvgInline
            | NodeKind::kSvgTSpan
            | NodeKind::kSvgTextPath
            | NodeKind::kSvgShape
            | NodeKind::kSvgImage
            | NodeKind::kSvgViewportContainer
    )
}

fn FragmentRect(rect: paint_input_types::FragmentPaintRect) -> PaintRect {
    PaintRect {
        x: rect.offset.x,
        y: rect.offset.y,
        width: rect.size.width,
        height: rect.size.height,
    }
}

fn LocalCullRect(local_cull_rect: Option<PaintRect>) -> CullRect {
    local_cull_rect.map_or_else(CullRect::Infinite, CullRect::FromRect)
}

/// Source: `paint_layer_painter.cc:192-208`.
///
/// In the local border box space of the contents cull rect it is tested
/// against (`contents_visual_rect.Move(fragment.PaintOffset())`), so it
/// moves by the LOCAL paint offset.
#[doc(hidden)]
pub fn ContentsVisualRect(node: PaintObject<'_, '_>) -> Option<PaintRect> {
    let fragment = node.Fragment()?;
    let mut contents = FragmentRect(fragment.paint.PaintLayerContentsVisualRect()?);
    let paint_offset = node.LocalPaintOffset();
    contents.x += paint_offset.x;
    contents.y += paint_offset.y;
    if fragment.paint.SvgViewBox().is_some() {
        contents = SourceToDestinationRect(
            &LocalBorderBoxProperties(node).transform,
            &ContentsTransform(node),
            contents,
        )
        .map(PaintRect::enclosing)
        .unwrap_or_default();
    }
    Some(contents)
}

/// Source: `scoped_paint_state.cc:152-164`.
fn UpdatePreviousPaintResultForContents(node: PaintObject<'_, '_>) {
    // The in-flight result the walk lent and the cull rect are tested before
    // the source LayoutBox/PaintLayer reads; every condition is a pure
    // query. An object reached through the cursor alone has no in-flight
    // PaintLayerPainter result to downgrade.
    let Some(previous_paint_result) = node.previous_paint_result() else {
        return;
    };
    if previous_paint_result.get() != PaintResult::kFullyPainted {
        return;
    }
    let Some(contents_cull_rect) = node.cull_rect() else {
        return;
    };
    let Some(fragment) = node.Fragment() else {
        return;
    };
    if !fragment.paint.IsLayoutBox()
        || !fragment.paint.PaintLayerStateIsAuthoritative()
        || fragment.paint.PaintLayerClientId() == 0
    {
        return;
    }
    let Some(contents_visual_rect) = ContentsVisualRect(node) else {
        return;
    };
    if !contents_cull_rect.contains(contents_visual_rect) {
        previous_paint_result.set(PaintResult::kMayBeClippedByCullRect);
    }
}

/// Source: `scoped_paint_state.h:18-94` and
/// `scoped_paint_state.cc:16-48,70-80,93-121`.
///
/// PaintObject names the painted occurrence's FragmentData and
/// ObjectPaintProperties. The scope therefore borrows it instead of reconstructing an
/// object-property decision from style or display values.
pub struct ScopedPaintState<'n, 'f, 'c, 'o> {
    node: PaintObject<'n, 'f>,
    input_paint_info: PaintInfo<'c, 'o>,
    paint_offset: Offset,
    _chunk_properties: Option<ScopedPaintChunkProperties<'c, PaintContext<'o>>>,
    paint_offset_translation_as_drawing: bool,
}

impl<'n, 'f, 'c, 'o> ScopedPaintState<'n, 'f, 'c, 'o> {
    pub fn new(node: PaintObject<'n, 'f>, paint_info: &PaintInfo<'c, 'o>) -> Self {
        let mut adjusted_paint_info = *paint_info;
        adjusted_paint_info.SetCullRect(LocalCullRect(node.self_cull_rect()));
        let Some(fragment) = node.Fragment() else {
            return Self {
                node,
                input_paint_info: adjusted_paint_info,
                paint_offset: Offset {
                    x: f64::MAX / 4.0,
                    y: f64::MAX / 4.0,
                },
                _chunk_properties: None,
                paint_offset_translation_as_drawing: false,
            };
        };

        // PaintLayerPainter already installed LocalBorderBoxProperties for a
        // self-painting layer, and overlay controls are painted in that same
        // layer-owned state.
        let layer_adjusted = paint_info.phase == PaintPhase::kOverlayOverflowControls
            || (node.is_paint_layer() && node.is_self_painting_layer());
        let svg_child = IsSvgLayoutChild(fragment.paint.SourceKind());
        // Source: scoped_paint_state.cc:56-81. The occurrence's own
        // ObjectPaintProperties::PaintOffsetTranslation slot.
        let paint_offset_translation = PaintOffsetTranslation(node);
        let paint_offset_translation_as_drawing = !layer_adjusted
            && !svg_child
            && paint_offset_translation.is_some()
            && paint_info.context.borrow().InDrawingRecorder();
        if paint_offset_translation_as_drawing {
            let translation = paint_artifact::property_cell::with_access(|access| {
                *paint_offset_translation.unwrap().Matrix(access)
            });
            paint_info.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase: paint_info.phase,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
            paint_info.context.borrow_mut().Append(
                DisplayItem {
                    r#type: DisplayItemType::kConcat,
                    phase: paint_info.phase,
                    node_id: fragment.ViewNodeId(),
                    transform: TranslationTransform(translation.values[12], translation.values[13]),
                    ..Default::default()
                },
                node,
            );
        }
        if !layer_adjusted && !svg_child && !paint_offset_translation_as_drawing {
            // ObjectPaintProperties has no ElementCanvasTransform slot in the
            // current typed boundary. The other individual-transform assertions
            // remain runtime checks, matching ScopedPaintState's source contract.
            debug_assert!(!HasOwnPropertyRole(node, PaintPropertyRole::Translate));
            debug_assert!(!HasOwnPropertyRole(node, PaintPropertyRole::Rotate));
            debug_assert!(!HasOwnPropertyRole(node, PaintPropertyRole::Scale));
            debug_assert!(!HasOwnPropertyRole(node, PaintPropertyRole::Offset));
        }
        let chunk_properties = if paint_info.phase == PaintPhase::kMask {
            // PaintLayerPainter's source path installs MaskProperties before
            // entering the object painter. Rechrom retains that source slot on
            // the node and installs it at this package boundary.
            Some(ScopedPaintChunkProperties::mask(paint_info.context, node))
        } else if layer_adjusted || svg_child || paint_offset_translation_as_drawing {
            None
        } else if fragment.IsPageBorderBox() {
            // The detached @page border box paints document decorations in
            // document space, not its fitted page-container space.
            Some(ScopedPaintChunkProperties::new(
                paint_info.context,
                node,
                DisplayItemIdType::PaintPhaseToDrawingType(paint_info.phase),
            ))
        } else if OwnsTransformOrEffect(node) {
            Some(ScopedPaintChunkProperties::new(
                paint_info.context,
                node,
                DisplayItemIdType::PaintPhaseToDrawingType(paint_info.phase),
            ))
        } else {
            None
        };

        Self {
            node,
            input_paint_info: adjusted_paint_info,
            paint_offset: node.PaintOffset(),
            _chunk_properties: chunk_properties,
            paint_offset_translation_as_drawing,
        }
    }

    /// Whether `new(node, paint_info)` would install neither chunk properties
    /// nor a drawing PaintOffsetTranslation, so that the state it builds is
    /// exactly `ForCullTest`. The tests mirror `new`'s branches, cheapest
    /// node facts first.
    pub fn InstallsNothing(node: PaintObject<'_, '_>, paint_info: &PaintInfo<'_, '_>) -> bool {
        let Some(fragment) = node.Fragment() else {
            return false;
        };
        if paint_info.phase == PaintPhase::kMask {
            return false;
        }
        if paint_info.phase == PaintPhase::kOverlayOverflowControls
            || (node.is_paint_layer() && node.is_self_painting_layer())
        {
            return true;
        }
        let may_install = OwnsTransformOrEffect(node)
            || (PaintOffsetTranslation(node).is_some()
                && paint_info.context.borrow().InDrawingRecorder());
        if !may_install && !fragment.IsPageBorderBox() {
            return true;
        }
        IsSvgLayoutChild(fragment.paint.SourceKind())
    }

    /// The state `new` builds when `InstallsNothing` holds: the local cull
    /// rect and the node's paint offset, with no scope.
    pub fn ForCullTest(node: PaintObject<'n, 'f>, paint_info: &PaintInfo<'c, 'o>) -> Self {
        Self::unadjusted(node, paint_info, node.PaintOffset())
    }

    fn unadjusted(
        node: PaintObject<'n, 'f>,
        paint_info: &PaintInfo<'c, 'o>,
        paint_offset: Offset,
    ) -> Self {
        let mut adjusted_paint_info = *paint_info;
        adjusted_paint_info.SetCullRect(LocalCullRect(node.self_cull_rect()));
        Self {
            node,
            input_paint_info: adjusted_paint_info,
            paint_offset,
            _chunk_properties: None,
            paint_offset_translation_as_drawing: false,
        }
    }

    pub fn GetPaintInfo(&self) -> &PaintInfo<'c, 'o> {
        &self.input_paint_info
    }

    pub fn MutablePaintInfo(&mut self) -> &mut PaintInfo<'c, 'o> {
        &mut self.input_paint_info
    }

    pub fn PaintOffset(&self) -> Offset {
        self.paint_offset
    }

    pub fn FragmentToPaint(&self) -> Option<&FragmentPaintData> {
        self.node.Fragment()
    }

    pub fn LocalRectIntersectsCullRect(&self, local_rect: PaintRect) -> bool {
        self.input_paint_info
            .IntersectsCullRect(local_rect, self.paint_offset)
    }
}

impl Drop for ScopedPaintState<'_, '_, '_, '_> {
    fn drop(&mut self) {
        if !self.paint_offset_translation_as_drawing {
            return;
        }
        debug_assert!(self.input_paint_info.context.borrow().InDrawingRecorder());
        let node_id = self
            .node
            .Fragment()
            .map_or(0, |fragment| fragment.ViewNodeId());
        self.input_paint_info.context.borrow_mut().Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase: self.input_paint_info.phase,
                node_id,
                ..Default::default()
            },
            self.node,
        );
    }
}

/// Source: `scoped_paint_state.h:98-116` and
/// `scoped_paint_state.cc:130-164`.
///
/// The resident tree already owns the adjusted paint offset and cull state.
/// This scope installs ContentsProperties and performs the source layer-result
/// update while retaining paint_record's existing package boundary.
pub struct ScopedBoxContentsPaintState<'n, 'f, 'c, 'o> {
    state: ScopedPaintState<'n, 'f, 'c, 'o>,
    _chunk_properties: Option<ScopedPaintChunkProperties<'c, PaintContext<'o>>>,
}

impl<'n, 'f, 'c, 'o> ScopedBoxContentsPaintState<'n, 'f, 'c, 'o> {
    pub fn from_state(
        input: &ScopedPaintState<'n, 'f, 'c, 'o>,
        node: PaintObject<'n, 'f>,
    ) -> Self {
        Self::with_offset(input.GetPaintInfo(), input.PaintOffset(), node)
    }

    pub fn new(paint_info: &PaintInfo<'c, 'o>, node: PaintObject<'n, 'f>) -> Self {
        Self::with_offset(paint_info, node.PaintOffset(), node)
    }

    fn with_offset(
        paint_info: &PaintInfo<'c, 'o>,
        paint_offset: Offset,
        node: PaintObject<'n, 'f>,
    ) -> Self {
        debug_assert!(!matches!(
            paint_info.phase,
            PaintPhase::kSelfOutlineOnly | PaintPhase::kMask
        ));
        let mut state = ScopedPaintState::unadjusted(node, paint_info, paint_offset);
        let Some(fragment) = node.Fragment() else {
            return Self {
                state,
                _chunk_properties: None,
            };
        };
        if !fragment.paint.IsLayoutBox() {
            return Self {
                state,
                _chunk_properties: None,
            };
        }
        // Source: scoped_paint_state.cc:143-150. A ScrollTranslation (the
        // contents transform differs from the border-box transform) adds the
        // box's ScrollOrigin().
        if !Arc::ptr_eq(
            &LocalBorderBoxProperties(node).transform,
            &ContentsTransform(node),
        ) {
            if let Some(scroll_origin) = fragment.ViewScrollOrigin() {
                state.paint_offset.x += scroll_origin.x;
                state.paint_offset.y += scroll_origin.y;
            }
        }
        state
            .input_paint_info
            .SetCullRect(LocalCullRect(node.cull_rect()));
        let chunk_properties = Some(ScopedPaintChunkProperties::contents(
            paint_info.context,
            node,
            paint_info.phase,
        ));
        UpdatePreviousPaintResultForContents(node);
        Self {
            state,
            _chunk_properties: chunk_properties,
        }
    }

    pub fn GetPaintInfo(&self) -> &PaintInfo<'c, 'o> {
        self.state.GetPaintInfo()
    }

    pub fn MutablePaintInfo(&mut self) -> &mut PaintInfo<'c, 'o> {
        self.state.MutablePaintInfo()
    }

    pub fn PaintOffset(&self) -> Offset {
        self.state.PaintOffset()
    }

    pub fn FragmentToPaint(&self) -> Option<&FragmentPaintData> {
        self.state.FragmentToPaint()
    }

    pub fn LocalRectIntersectsCullRect(&self, local_rect: PaintRect) -> bool {
        self.state.LocalRectIntersectsCullRect(local_rect)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pre_paint_tree_walk::PaintTreeNode;
    use layout::result::{FragmentPaintData, ScrollContainerPaintData};
    use paint_input_types::FragmentPaintRect;
    use paint_input_types::layout_input::{Offset, Size};
    use std::cell::RefCell;

    use crate::paint_context::PaintContext;

    fn layer_with_contents(contents_width: f64, cull_width: f64) -> PaintTreeNode<'static> {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.is_layout_box = true;
        fragment.paint.paint_layer_state_is_authoritative = true;
        fragment.paint.paint_layer_client_id = 7;
        fragment.paint.paint_layer_contents_visual_rect = Some(FragmentPaintRect {
            offset: Offset::default(),
            size: Size {
                width: contents_width,
                height: 10.0,
            },
        });
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.cull_rect = Some(PaintRect {
            width: cull_width,
            height: 10.0,
            ..Default::default()
        });
        node.previous_paint_result.set(PaintResult::kFullyPainted);
        node
    }

    #[test]
    fn contents_scope_marks_layer_result_when_contents_cull_is_incomplete() {
        let clipped = layer_with_contents(20.0, 10.0);
        let mut output = crate::PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        {
            let info = PaintInfo::new(&context, PaintPhase::kForeground);
            let _scope = ScopedBoxContentsPaintState::new(&info, crate::paint_object::PaintObject::Fixture(&clipped));
        }
        assert_eq!(
            clipped.previous_paint_result.get(),
            PaintResult::kMayBeClippedByCullRect
        );

        let contained = layer_with_contents(10.0, 20.0);
        {
            let info = PaintInfo::new(&context, PaintPhase::kForeground);
            let _scope = ScopedBoxContentsPaintState::new(&info, crate::paint_object::PaintObject::Fixture(&contained));
        }
        assert_eq!(
            contained.previous_paint_result.get(),
            PaintResult::kFullyPainted
        );
    }

    #[test]
    fn object_scope_skips_self_painting_layers_and_svg_children() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.applies_transform = true;
        let parent = node.properties.nodes.transform.clone();
        node.properties.nodes.transform = Arc::new({
            let mut transform = (*node.properties.nodes.transform).clone();
            transform.id = 17;
            transform.state_mut().parent = Some(parent);
            transform
        });

        let mut output = crate::PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        let input = context.borrow().chunk_properties();
        let info = PaintInfo::new(&context, PaintPhase::kForeground);
        {
            let _state = ScopedPaintState::new(crate::paint_object::PaintObject::Fixture(&node), &info);
            assert!(Arc::ptr_eq(
                &context.borrow().chunk_properties().transform,
                &node.properties.nodes.transform
            ));
        }
        assert!(context.borrow().chunk_properties().same_nodes(&input));

        node.is_paint_layer = true;
        node.is_self_painting_layer = true;
        {
            let _state = ScopedPaintState::new(crate::paint_object::PaintObject::Fixture(&node), &info);
            assert!(context.borrow().chunk_properties().same_nodes(&input));
        }

        node.is_paint_layer = false;
        node.is_self_painting_layer = false;
        node.fragment.as_mut().unwrap().paint.source_kind = NodeKind::kSvgShape;
        {
            let _state = ScopedPaintState::new(crate::paint_object::PaintObject::Fixture(&node), &info);
            assert!(context.borrow().chunk_properties().same_nodes(&input));
        }

        node.fragment.as_mut().unwrap().paint.source_kind = NodeKind::kBox;
        node.fragment.as_mut().unwrap().paint.is_page_border_box = true;
        node.applies_transform = false;
        {
            let _state = ScopedPaintState::new(crate::paint_object::PaintObject::Fixture(&node), &info);
            assert!(Arc::ptr_eq(
                &context.borrow().chunk_properties().transform,
                &node.properties.nodes.transform
            ));
        }
        assert!(context.borrow().chunk_properties().same_nodes(&input));
    }

    #[test]
    fn object_scope_records_paint_offset_translation_inside_drawing() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.display_item_client_id = 9;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let parent = node.properties.nodes.transform.clone();
        let translation = Arc::new({
            let mut transform = (*node.properties.nodes.transform).clone();
            transform.id = 18;
            transform.state_mut().parent = Some(parent);
            transform.state_mut().matrix = TranslationTransform(4.0, 6.0);
            transform
        });
        node.paint_offset_translation = Some(translation.clone());
        node.properties.nodes.transform = translation;
        node.applies_transform = true;

        let mut output = crate::PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        context.borrow_mut().BeginDrawingRecorder(
            crate::paint_object::PaintObject::Fixture(&node),
            DisplayItemIdType::kBoxDecorationBackground,
            PaintRect::default(),
        );
        let info = PaintInfo::new(&context, PaintPhase::kForeground);
        {
            let _state = ScopedPaintState::new(crate::paint_object::PaintObject::Fixture(&node), &info);
        }
        context.borrow_mut().EndDrawingRecorder();
        drop(context);

        assert_eq!(output.items.len(), 3);
        assert_eq!(output.items[0].r#type, DisplayItemType::kSave);
        assert_eq!(output.items[1].r#type, DisplayItemType::kConcat);
        assert_eq!(output.items[1].transform.values[12], 4.0);
        assert_eq!(output.items[1].transform.values[13], 6.0);
        assert_eq!(output.items[2].r#type, DisplayItemType::kRestore);
    }

    #[test]
    fn object_scope_consumes_local_cull_without_root_reprojection() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        let parent = node.properties.nodes.transform.clone();
        node.properties.nodes.transform = Arc::new({
            let mut transform = (*node.properties.nodes.transform).clone();
            transform.lifecycle = Default::default();
            transform.id = 20;
            transform.state_mut().parent = Some(parent);
            transform.state_mut().matrix = TranslationTransform(0.0, 52.0);
            transform
        });
        let local_cull = PaintRect {
            x: 0.0,
            y: 0.0,
            width: 320.0,
            height: 52.0,
        };
        node.self_cull_rect = Some(local_cull);

        let mut output = crate::PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        let info = PaintInfo::new(&context, PaintPhase::kForeground);
        let state = ScopedPaintState::new(crate::paint_object::PaintObject::Fixture(&node), &info);
        assert_eq!(state.GetPaintInfo().GetCullRect().Rect(), Some(local_cull));
        assert!(state.LocalRectIntersectsCullRect(PaintRect {
            x: 0.0,
            y: 3.0,
            width: 100.0,
            height: 19.0,
        }));
    }

    #[test]
    fn contents_scope_uses_scroll_origin_and_contents_cull() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.has_source = true;
        fragment.paint.is_layout_box = true;
        fragment.paint.scroll_container = Some(ScrollContainerPaintData {
            compositor_element_id: Default::default(),
            scrollable_axes: [true, true],
            scroll_origin: Offset { x: 7.0, y: 11.0 },
            scroll_position: Offset::default(),
            background_needs_repaint_on_scroll: None,
            prefers_non_composited_scrolling: None,
            scroll_snap_type: None,
            container_rect: Default::default(),
            scrolling_background_visual_rect: Default::default(),
            minimum_scroll_offset: Offset::default(),
            maximum_scroll_offset: Offset::default(),
            user_scrollable_horizontal: true,
            user_scrollable_vertical: true,
            scrolling_background_client_id: 0,
            scrolling_background_client_invalidation_reason: None,
            scrolling_background_client_is_cacheable: false,
            scrolling_background_client_is_just_created: Default::default(),
        });
        let mut node = PaintTreeNode::default();
        node.SetOwnedFragmentForTesting(&fragment);
        node.paint_offset = Offset { x: 3.0, y: 5.0 };
        let parent = node.contents_properties.nodes.transform.clone();
        node.contents_properties.nodes.transform = Arc::new({
            let mut transform = (*node.contents_properties.nodes.transform).clone();
            transform.id = 19;
            transform.state_mut().parent = Some(parent);
            transform
        });
        node.self_cull_rect = Some(PaintRect {
            width: 5.0,
            height: 5.0,
            ..Default::default()
        });
        node.cull_rect = Some(PaintRect {
            x: 10.0,
            y: 15.0,
            width: 20.0,
            height: 20.0,
        });

        let mut output = crate::PaintRecording::default();
        let context = RefCell::new(PaintContext::new(&mut output));
        let info = PaintInfo::new(&context, PaintPhase::kForeground);
        let state = ScopedBoxContentsPaintState::new(&info, crate::paint_object::PaintObject::Fixture(&node));
        assert_eq!(state.PaintOffset(), Offset { x: 10.0, y: 16.0 });
        assert!(state.LocalRectIntersectsCullRect(PaintRect {
            width: 1.0,
            height: 1.0,
            ..Default::default()
        }));
        assert!(!state.LocalRectIntersectsCullRect(PaintRect {
            x: 100.0,
            y: 100.0,
            width: 1.0,
            height: 1.0,
        }));
    }
}
