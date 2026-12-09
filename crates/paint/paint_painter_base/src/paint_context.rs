#![allow(non_snake_case)]

use foundation::TrustedIdentityHashMap as HashMap;
use paint_input_types::PaintGlyphRun;
#[cfg(test)]
use paint_input_types::paint_input::PaintBlendMode;
use layout::result::PaintFragmentCursor;
use std::sync::Arc;

use crate::display_item_client_info::FragmentDisplayItemClientInfo as _;
use crate::paint_object::PaintObject;
use crate::painter_registry::PainterRegistry;
use paint_artifact::contoured_border_geometry::UniformCornerRadius;
use paint_artifact::display_item_id::{DisplayItemId, DisplayItemIdType};
use paint_artifact::paint_property_tree::ClipPaintPropertyNode;
use paint_artifact::paint_property_tree::PropertyTreeState;
use paint_artifact::property_cell::PropertyAccess;
use paint_artifact::{
    DisplayItem, DisplayItemClientInfo, DisplayItemType, GraphicsContext, GraphicsContextOwner,
    PaintPhase, PaintRecording, PaintRect, ScopedPaintChunkProperties,
};
#[cfg(test)]
use paint_artifact::drawing_display_item::{CalculateRectKnownToBeOpaqueForRecord, DrawingBackgroundColor};
#[cfg(test)]
use paint_artifact::{RasterEffectOutset, RecordedDisplayItem, RecordedDisplayItemKind};
use paint_input_types::layout_input::Offset;
use paint_input_types::paint_input::PaintCornerRadii;
use prepaint::object_paint_properties::ObjectPaintProperties;
use crate::paint_object::StyleMaskAdjustedOpacity;

// ---------------------------------------------------------------------------
// FragmentData reads.
//
// Chromium's paint scopes read the painted occurrence's FragmentData:
// LocalBorderBoxProperties (fragment_data.h:137-142), ContentsProperties
// (fragment_data.h:170-177) and the ObjectPaintProperties slots
// (scoped_paint_state.cc:42-111, paint_layer_painter.cc:722-729). PrePaint
// keeps that FragmentData current for every walked node; only hand-built
// fixtures have none, and they keep PaintObject's node-backed PrePaint copies.
// ---------------------------------------------------------------------------

/// The occurrence's own ObjectPaintProperties (fragment_data.h:104-110), or
/// None for an object without property nodes. `None` also for a fixture
/// without FragmentData; callers needing the fixture fallback test
/// `FragmentData()` themselves.
pub fn OwnPaintProperties<'n>(
    node: PaintObject<'n, '_>,
) -> Option<&'n ObjectPaintProperties> {
    node.FragmentData()?.PaintProperties()
}

/// Source: fragment_data.h:137-142 `LocalBorderBoxProperties`.
pub fn LocalBorderBoxProperties<'n>(
    node: PaintObject<'n, '_>,
) -> &'n PropertyTreeState {
    node.properties()
}

/// Source: fragment_data.h:170-177 `ContentsProperties`.
pub fn ContentsProperties(node: PaintObject<'_, '_>) -> PropertyTreeState {
    match node.FragmentData() {
        Some(data) if data.HasLocalBorderBoxProperties() => data.ContentsProperties(),
        _ => node.contents_properties(),
    }
}

/// Source: fragment_data.cc:111-121 `ContentsClip`.
pub fn ContentsClip(node: PaintObject<'_, '_>) -> Arc<ClipPaintPropertyNode> {
    match node.FragmentData() {
        Some(data) if data.HasLocalBorderBoxProperties() => data.ContentsClip(),
        _ => node.contents_properties().clip,
    }
}

/// Source: fragment_data.cc:67-87 `ContentsTransform`.
pub fn ContentsTransform(
    node: PaintObject<'_, '_>,
) -> Arc<crate::paint_property_tree::TransformPaintPropertyNode> {
    match node.FragmentData() {
        Some(data) if data.HasLocalBorderBoxProperties() => data.ContentsTransform(),
        _ => node.contents_properties().transform,
    }
}

/// Source: object_paint_properties.h `PaintOffsetTranslation()`.
pub fn PaintOffsetTranslation<'n>(
    node: PaintObject<'n, '_>,
) -> Option<&'n Arc<crate::paint_property_tree::TransformPaintPropertyNode>> {
    node.paint_offset_translation()
}

/// Source: paint_layer_painter.cc:722-729. The kMask phase paints in the
/// LocalBorderBoxProperties with the Mask effect and its output clip.
pub fn MaskProperties(node: PaintObject<'_, '_>) -> PropertyTreeState {
    node.mask_properties().expect("Mask paint properties")
}

/// A clip slot's rect and radii in the flat replay space. The builder placed
/// the flat rect into the node's property space by adding the node's
/// paint_snap_offset (PropertySpaceRect); the flat stream removes it again.
fn FlatClipRect(
    node: PaintObject<'_, '_>,
    clip: &ClipPaintPropertyNode,
    access: &PropertyAccess,
) -> (PaintRect, PaintCornerRadii) {
    let mut rect = clip
        .PaintClipRect(access)
        .expect("object clip slots own a finite rect");
    rect.x -= node.paint_snap_offset().x;
    rect.y -= node.paint_snap_offset().y;
    (rect, clip.PaintClipRadii(access))
}

/// Which own scopes of an object the flat replay stream opens, read from its
/// ObjectPaintProperties slots (the slots ScopedPaintChunkProperties and
/// ScopedPaintState read, scoped_paint_state.cc:42-111). Every flag mirrors
/// the PrePaint builder condition that creates the slot:
///
/// - `clip_path`: ClipPathClip holding a single path (one authored path or
///   one reference child); several reference children paint as a mask.
/// - `overflow_clip`, `css_clip`, `filter`, `mask`: their slots.
/// - `backdrop_filter`: BackdropFilterClip, created exactly for a backdrop
///   filter effect.
/// - `opacity`: Effect with a non-opaque style opacity (the value the
///   SaveLayerAlpha replays; a directly updated compositor opacity does not
///   change the recorded layer).
/// - `blend`: Effect with a blend mode or isolating descendant blending
///   (NeedsCssBlendEffect).
#[derive(Clone, Copy, Default)]
pub struct ObjectReplayScopes {
    pub clip_path: bool,
    pub overflow_clip: bool,
    pub css_clip: bool,
    pub opacity: bool,
    pub blend: bool,
    pub filter: bool,
    pub backdrop_filter: bool,
    pub mask: bool,
}

impl ObjectReplayScopes {
    pub fn Of(node: PaintObject<'_, '_>) -> Self {
        let Some(data) = node.FragmentData() else {
            return Self::FromPrePaintCopies(node);
        };
        let Some(properties) = data.PaintProperties() else {
            return Self::default();
        };
        let (opacity, blend) = match properties.Effect() {
            Some(effect) => {
                let opacity = node
                    .Fragment()
                    .and_then(|fragment| fragment.Style())
                    .is_some_and(|style| StyleMaskAdjustedOpacity(style) != 1.0);
                let blend = paint_artifact::property_cell::with_access(|access| {
                    let state = effect.state(access);
                    state.blend_mode
                        != paint_input_types::paint_input::PaintBlendMode::kNormal
                        || state.isolates_blending
                });
                (opacity, blend)
            }
            None => (false, false),
        };
        Self {
            clip_path: properties.ClipPathClip().is_some_and(|clip| {
                paint_artifact::property_cell::with_access(|access| {
                    clip.ClipPath(access)
                        .is_none_or(|path| path.paths().len() <= 1)
                })
            }),
            overflow_clip: properties.OverflowClip().is_some(),
            css_clip: properties.CssClip().is_some(),
            opacity,
            blend,
            filter: properties.Filter().is_some(),
            backdrop_filter: properties.BackdropFilterClip().is_some(),
            mask: properties.Mask().is_some(),
        }
    }

    /// Hand-built fixtures without FragmentData.
    fn FromPrePaintCopies(node: PaintObject<'_, '_>) -> Self {
        Self {
            clip_path: node.applies_clip_path() && node.local_clip_path_children().len() <= 1,
            overflow_clip: node.applies_overflow_clip() && node.local_clip().is_some(),
            css_clip: node.applies_css_clip(),
            opacity: node.applies_opacity(),
            blend: node.applies_blend(),
            filter: node.applies_filter(),
            backdrop_filter: node.applies_backdrop_filter(),
            mask: node.applies_mask(),
        }
    }

    /// Whether the object owns a transform-scope slot (HasOwnTransformScope),
    /// an Effect or a Filter: whether ScopedPaintState may install the
    /// object's own chunk properties.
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
}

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

/// Source: object_paint_properties.h: whether the occurrence owns the slot of
/// `role` (fixtures keep the PrePaint key log).
pub fn HasOwnPropertyRole(
    node: PaintObject<'_, '_>,
    role: crate::paint_property_tree::PaintPropertyRole,
) -> bool {
    match node.FragmentData() {
        Some(data) => data.HasPropertyRole(role),
        None => node.HasOwnPropertyRole(role),
    }
}

/// The aggregation scope's thread-local timing facts. The aggregator's style
/// and property state are read from the borrowed node only when a text paint
/// was actually reported into the scope (TextPaintTimingDetector records an
/// aggregator once, text_paint_timing_detector.cc RecordAggregatedText), so
/// an aggregation that paints nothing (every cached frame) costs no style
/// projection or property-node references.
struct TextPaintAggregation {
    node_id: u64,
    identity: u64,
    rect: PaintRect,
    ignore_depth: i32,
    document_element_is_invisible: bool,
}
/// Matches ScopedPaintTimingDetectorBlockPaintHook's stack lifetime. This
/// guard owns no layout geometry and runs no callback into another engine.
pub struct ScopedTextPaintAggregation<'c, 'o, 'n, 'f> {
    context: &'c std::cell::RefCell<PaintContext<'o>>,
    node: PaintObject<'n, 'f>,
    active: bool,
}
impl<'c, 'o, 'n, 'f> ScopedTextPaintAggregation<'c, 'o, 'n, 'f> {
    pub fn new(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'n, 'f>,
        foreground: bool,
    ) -> Self {
        let active = foreground && context.borrow_mut().BeginTextPaintAggregation(node);
        Self {
            context,
            node,
            active,
        }
    }
}
impl Drop for ScopedTextPaintAggregation<'_, '_, '_, '_> {
    fn drop(&mut self) {
        if self.active {
            self.context.borrow_mut().EndTextPaintAggregation(self.node);
        }
    }
}

/// core/paint's paint context: PaintInfo::context's GraphicsContext (the
/// recording state, `paint_artifact::GraphicsContext`) plus the painting
/// state core/paint keeps beside it for one recording (editing and caret
/// state, shaped glyph runs, resident foreign layers, paint timing scopes
/// and the painter registry). Dereferences to the GraphicsContext, so the
/// recorders and PaintController-facing calls go straight to it.
pub struct PaintContext<'o> {
    graphics: GraphicsContext<'o>,
    /// Multiple paint phases and decorations for one FragmentItem share the
    /// single payload built from ShapeResult during this recording.
    text_runs: HashMap<u64, Arc<Vec<PaintGlyphRun>>>,
    pub walk_metrics: paint_artifact::PaintWalkMetrics,
    pub caret: Option<crate::CaretPosition>,
    pub drag_caret: Option<crate::CaretPosition>,
    pub drag_caret_local_rect: Option<layout::values::LocalCaretRect>,
    pub text_control_selection:
        Option<layout::values::TextControlSelectionPaintState>,
    pub document_selection: Option<layout::values::DocumentSelection>,
    pub document_composition_markers:
        std::rc::Rc<[layout::values::DocumentCompositionMarker]>,
    pub selection_handles_visible: bool,
    pub caret_local_rect: Option<layout::values::LocalCaretRect>,
    /// Effective FrameCaret shape for this recording. IME composition forces
    /// this to bar independently of the owner's computed caret-shape.
    pub caret_shape: Option<paint_input_types::CaretShape>,
    document_element_is_invisible: bool,
    /// Resident compositor-owned layers keyed by their source DOM/Layout
    /// node.  Paint retains only the type-erased strong owner, matching
    /// Blink's LayoutObject -> cc::Layer hand-off without introducing a
    /// compositor dependency below Paint. The PaintEngine's owner map is
    /// borrowed for this recording rather than copied every frame.
    foreign_layers: Option<&'o HashMap<u64, Arc<dyn paint_artifact::ForeignLayer>>>,
    text_paint_aggregations: Vec<TextPaintAggregation>,
    paint_timing_root_properties: Option<PropertyTreeState>,
    /// The painter entry points the paint walk dispatches through, filled
    /// once by the facade (`paint::CreatePainterRegistry`).
    painters: &'o PainterRegistry,
}

impl<'o> std::ops::Deref for PaintContext<'o> {
    type Target = GraphicsContext<'o>;
    #[inline]
    fn deref(&self) -> &GraphicsContext<'o> {
        &self.graphics
    }
}

impl<'o> std::ops::DerefMut for PaintContext<'o> {
    #[inline]
    fn deref_mut(&mut self) -> &mut GraphicsContext<'o> {
        &mut self.graphics
    }
}

impl GraphicsContextOwner for PaintContext<'_> {
    #[inline]
    fn WithGraphicsContext<R>(&mut self, f: impl FnOnce(&mut GraphicsContext<'_>) -> R) -> R {
        f(&mut self.graphics)
    }
    #[inline]
    fn ReadGraphicsContext<R>(&self, f: impl FnOnce(&GraphicsContext<'_>) -> R) -> R {
        f(&self.graphics)
    }
}

impl<'o> PaintContext<'o> {
    fn FromGraphicsContext(graphics: GraphicsContext<'o>, editing: crate::EditingPaintState) -> Self {
        Self {
            graphics,
            text_runs: HashMap::default(),
            walk_metrics: Default::default(),
            caret: editing.caret,
            drag_caret: editing.drag_caret,
            drag_caret_local_rect: None,
            text_control_selection: editing.text_control_selection,
            document_selection: editing.document_selection,
            document_composition_markers: editing.document_composition_markers,
            selection_handles_visible: editing.selection_handles_visible,
            caret_local_rect: None,
            caret_shape: None,
            document_element_is_invisible: false,
            foreign_layers: None,
            text_paint_aggregations: Vec::new(),
            paint_timing_root_properties: None,
            painters: &crate::painter_registry::UNREGISTERED_PAINTERS,
        }
    }

    pub fn new(output: &'o mut PaintRecording) -> Self {
        Self::FromGraphicsContext(
            GraphicsContext::new(output),
            crate::EditingPaintState {
                caret: None,
                drag_caret: None,
                text_control_selection: None,
                document_selection: None,
                selection_handles_visible: false,
                document_composition_markers: Default::default(),
            },
        )
    }

    pub fn WithEditing(output: &'o mut PaintRecording, editing: crate::EditingPaintState) -> Self {
        Self::WithEditingAndCache(output, editing, None)
    }

    pub fn WithEditingAndCache(
        output: &'o mut PaintRecording,
        editing: crate::EditingPaintState,
        previous: Option<Arc<PaintRecording>>,
    ) -> Self {
        Self::WithEditingAndPersistentCache(
            output,
            editing,
            previous,
            paint_artifact::SubsequencesData::default(),
        )
    }

    pub fn WithEditingAndPersistentCache(
        output: &'o mut PaintRecording,
        editing: crate::EditingPaintState,
        previous: Option<Arc<PaintRecording>>,
        previous_subsequences: paint_artifact::SubsequencesData,
    ) -> Self {
        Self::FromGraphicsContext(
            GraphicsContext::WithPreviousAndSubsequences(output, previous, previous_subsequences),
            editing,
        )
    }

    pub fn WithCaret(output: &'o mut PaintRecording, caret: Option<crate::CaretPosition>) -> Self {
        Self::WithEditing(
            output,
            crate::EditingPaintState {
                caret,
                drag_caret: None,
                text_control_selection: None,
                document_selection: None,
                selection_handles_visible: false,
                document_composition_markers: Default::default(),
            },
        )
    }

    /// Bind the facade's painter registry for this recording.
    pub fn BindPainterRegistry(&mut self, painters: &'o PainterRegistry) {
        self.painters = painters;
    }

    /// The painter entry points the paint walk dispatches through.
    #[inline]
    pub fn Painters(&self) -> &'o PainterRegistry {
        self.painters
    }

    pub fn BindPaintTimingRoot(&mut self, root: PaintObject<'_, '_>) {
        self.paint_timing_root_properties = Some(root.properties().clone());
    }
    fn BeginTextPaintAggregation(&mut self, node: PaintObject<'_, '_>) -> bool {
        use paint_artifact::ignore_paint_timing_scope::IgnorePaintTimingScope as Ignore;
        if Ignore::IgnoreDepth() > 1 {
            return false;
        }
        let Some((node_id, identity)) = node
            .SourceCursor()
            .and_then(|cursor| cursor.TextPaintTimingAggregator())
        else {
            return false;
        };
        self.text_paint_aggregations.push(TextPaintAggregation {
            node_id,
            identity,
            rect: PaintRect::default(),
            ignore_depth: Ignore::IgnoreDepth(),
            document_element_is_invisible: Ignore::IsDocumentElementInvisible(),
        });
        true
    }
    pub fn NotifyTextPaint(&mut self, visual_rect: PaintRect) {
        if paint_artifact::ignore_paint_timing_scope::IgnorePaintTimingScope::ShouldIgnore() {
            return;
        }
        if let Some(aggregation) = self.text_paint_aggregations.last_mut() {
            aggregation.rect.union(visual_rect);
        }
    }
    fn EndTextPaintAggregation(&mut self, node: PaintObject<'_, '_>) {
        use paint_artifact::geometry_mapper_source::{
            float_clip_rect::FloatClipRect,
            geometry_mapper::GeometryMapper,
            native::{NativeGeometryMapperContext, NativeGeometryState},
        };
        let aggregation = self
            .text_paint_aggregations
            .pop()
            .expect("matching text paint scope");
        if aggregation.rect.is_empty() {
            return;
        }
        // The text's live style: its visited-dependent color, TextShadow()
        // and TextStrokeWidth() (text_fragment_painter.cc paint timing).
        let style = node.Style();
        let color_is_fully_transparent =
            layout_style_paint::visited_dependent_color::VisitedDependentColorFast(
                style,
                layout_style_paint::visited_dependent_color::ColorLonghand::kColor,
            )
            .Alpha()
                <= 0.0;
        let has_text_shadow = unsafe { style.TextShadow().as_ref() }
            .is_some_and(|shadows| !shadows.Shadows().is_empty());
        let has_text_stroke = style.TextStrokeWidth() != 0.0;
        let root = self
            .paint_timing_root_properties
            .as_ref()
            .expect("timing root bound before native Paint");
        let rect = aggregation.rect;
        let mut mapped = FloatClipRect::FromRect(paint_artifact::source_geometry::RectF::FromXYWH(
            rect.x as f32,
            rect.y as f32,
            rect.width as f32,
            rect.height as f32,
        ));
        let context = NativeGeometryMapperContext {
            singular_transform_fix:
                foundation::RuntimeEnabledFeatures::GeometryMapperSingularTransformFixEnabled(),
        };
        GeometryMapper::<NativeGeometryMapperContext>::LocalToAncestorVisualRect(
            &context,
            &NativeGeometryState::from_state(LocalBorderBoxProperties(node)),
            &NativeGeometryState::from_state(root),
            &mut mapped,
            foundation::OverlayScrollbarClipBehavior::kIgnoreOverlayScrollbarSize,
            Default::default(),
        );
        let mapped = mapped.Rect();
        self.graphics
            .RecordTextPaintObservation(paint_artifact::paint_timing::TextPaintObservation {
                node_id: aggregation.node_id,
                layout_object_identity: aggregation.identity,
                frame_visual_rect: aggregation.rect,
                local_root_visual_rect: PaintRect {
                    x: mapped.x() as f64,
                    y: mapped.y() as f64,
                    width: mapped.width() as f64,
                    height: mapped.height() as f64,
                },
                color_is_fully_transparent: color_is_fully_transparent,
                has_text_shadow: has_text_shadow,
                has_text_stroke: has_text_stroke,
                ignore_depth: aggregation.ignore_depth,
                document_element_is_invisible: aggregation.document_element_is_invisible,
            });
    }

    pub fn BindForeignLayers(
        &mut self,
        layers: &'o HashMap<u64, Arc<dyn paint_artifact::ForeignLayer>>,
    ) {
        self.foreign_layers = Some(layers);
    }

    pub fn ForeignLayerForNode(&self, node_id: u64) -> Option<Arc<dyn paint_artifact::ForeignLayer>> {
        self.foreign_layers.and_then(|layers| layers.get(&node_id).cloned())
    }

    /// Source: paint_layer_painter.cc:338-348. PaintEngine resolves the
    /// documentElement once from the immutable root fragment; every nested
    /// layer scope consumes the same document-global fact.
    pub fn SetDocumentElementIsInvisible(&mut self, invisible: bool) {
        self.document_element_is_invisible = invisible;
    }

    pub fn DocumentElementIsInvisible(&self) -> bool {
        self.document_element_is_invisible
    }

    /// The text fragment's own source cursor, which its PrePaint node holds.
    /// TextFragmentPainter paints from the InlineCursor it is constructed
    /// with (text_fragment_painter.h); it never searches the fragment tree.
    pub fn TextSource<'n>(node: PaintObject<'n, '_>) -> Option<PaintFragmentCursor<'n>> {
        node.SourceCursor().filter(|cursor| {
            matches!(
                cursor.ViewKind(),
                layout::result::FragmentKind::kText
                    | layout::result::FragmentKind::kGeneratedText
            )
        })
    }

    /// Resolve ShapeResult only after a cache miss has committed Paint to
    /// recording this text item. Later phases share the same immutable owner.
    pub fn TextGlyphRuns(&mut self, node: PaintObject<'_, '_>) -> Arc<Vec<PaintGlyphRun>> {
        let source = Self::TextSource(node);
        let Some(fragment_instance_id) = source.map(|cursor| cursor.FragmentInstanceId()) else {
            return Arc::new(Vec::new());
        };
        if let Some(runs) = self.text_runs.get(&fragment_instance_id) {
            return Arc::clone(runs);
        }
        let runs = source
            .and_then(PaintFragmentCursor::PaintGlyphRuns)
            .unwrap_or_else(|| Arc::new(Vec::new()));
        self.text_runs
            .insert(fragment_instance_id, Arc::clone(&runs));
        runs
    }

    /// Source: object_painter.cc:142-158 and paint_controller.cc:159-174.
    /// The caller selects the source visual rect and SVG/box opacity policy;
    /// this boundary supplies the canonical display-item identity and Layout
    /// event-handler facts retained on the immutable fragment.
    pub fn RecordHitTestData(
        &mut self,
        node: PaintObject<'_, '_>,
        rect: PaintRect,
        opaqueness: paint_artifact::PaintHitTestOpaqueness,
    ) {
        let fragment = node.Fragment().expect("hit-test fragment");
        self.RecordHitTestDataWithClient(
            node,
            fragment.paint.DisplayItemClientId(),
            DisplayItemClientInfo::from_fragment(fragment),
            rect,
            opaqueness,
        );
    }

    pub fn RecordHitTestDataWithClient(
        &mut self,
        node: PaintObject<'_, '_>,
        client_id: u64,
        client: DisplayItemClientInfo,
        rect: PaintRect,
        opaqueness: paint_artifact::PaintHitTestOpaqueness,
    ) {
        let fragment = node.Fragment().expect("hit-test fragment");
        self.graphics.RecordHitTestDataForClient(
            node,
            client_id,
            client,
            rect,
            fragment.paint.EffectiveAllowedTouchAction(),
            fragment.paint.InsideBlockingWheelEventHandler(),
            opaqueness,
        );
    }

    /// Source: box_painter.cc:30-33 and paint_controller.cc:190-202.
    pub fn RecordTrackedElementData(
        &mut self,
        node: PaintObject<'_, '_>,
        element_paint_rect: PaintRect,
        sub_rects: &[layout::values::TrackedElementSubRect],
    ) {
        let fragment = node.Fragment().expect("tracked-element fragment");
        self.RecordTrackedElementDataWithClient(
            node,
            fragment.paint.DisplayItemClientId(),
            DisplayItemClientInfo::from_fragment(fragment),
            element_paint_rect,
            sub_rects,
        );
    }

    pub fn RecordTrackedElementDataWithClient(
        &mut self,
        node: PaintObject<'_, '_>,
        client_id: u64,
        client: DisplayItemClientInfo,
        element_paint_rect: PaintRect,
        sub_rects: &[layout::values::TrackedElementSubRect],
    ) {
        use layout::values::{TrackedElementFrameToken, TrackedElementSubRectType};
        use paint_artifact::{
            PaintFrameToken, PaintTrackedElementRelativeRect, PaintTrackedElementSubRect,
            PaintTrackedElementSubRectType,
        };

        let frame_token = |token: TrackedElementFrameToken| match token {
            TrackedElementFrameToken::Local(value) => PaintFrameToken::Local(value),
            TrackedElementFrameToken::Remote(value) => PaintFrameToken::Remote(value),
        };
        let converted = sub_rects
            .iter()
            .map(|sub_rect| PaintTrackedElementSubRect {
                feature: sub_rect.feature,
                id: sub_rect.id,
                should_add_to_compositor_frame_metadata: sub_rect
                    .should_add_to_compositor_frame_metadata,
                should_exclude_fixed_and_sticky_occlusions: sub_rect
                    .should_exclude_fixed_and_sticky_occlusions,
                sub_rect: sub_rect
                    .sub_rect
                    .map(|relative| PaintTrackedElementRelativeRect {
                        rect: PaintRect {
                            x: f64::from(relative.x),
                            y: f64::from(relative.y),
                            width: f64::from(relative.width),
                            height: f64::from(relative.height),
                        },
                        r#type: match relative.r#type {
                            TrackedElementSubRectType::IntersectWithElementRect => {
                                PaintTrackedElementSubRectType::IntersectWithElementRect
                            }
                            TrackedElementSubRectType::NoIntersection => {
                                PaintTrackedElementSubRectType::NoIntersection
                            }
                        },
                    }),
                frame_token: sub_rect.frame_token.map(frame_token),
                parent_frame_token: sub_rect.parent_frame_token.map(PaintFrameToken::Local),
            })
            .collect::<Vec<_>>();
        node.Fragment().expect("tracked-element fragment");
        self.graphics.RecordTrackedElementDataForClient(
            node,
            client_id,
            client,
            element_paint_rect,
            &converted,
        );
    }

    /// `replace_chunk_id_and_properties_raw` with `node`'s drawing client
    /// and border-box properties (update_chunk_id_and_properties).
    pub fn replace_chunk_id_and_properties(
        &mut self,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) -> PropertyTreeState {
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        self.graphics.replace_chunk_id_and_properties_raw(
            DisplayItemId {
                client_id: fragment.paint.DisplayItemClientId(),
                r#type: item_type,
                fragment: node.DisplayItemFragment(),
            },
            DisplayItemClientInfo::from_fragment(fragment),
            LocalBorderBoxProperties(node).clone(),
        )
    }

    pub fn update_chunk_id_and_properties(
        &mut self,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) {
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        self.graphics.update_chunk_id_and_properties_ref_raw(
            DisplayItemId {
                client_id: fragment.paint.DisplayItemClientId(),
                r#type: item_type,
                fragment: node.DisplayItemFragment(),
            },
            DisplayItemClientInfo::from_fragment(fragment),
            LocalBorderBoxProperties(node),
        );
    }

    /// S7.0 evidence (S7 design section 4, counters 2 and 3): marks a flat
    /// replay scope fn for its duration and counts its entry inside a
    /// DrawingRecorder. Inert unless RECHROM_TRACE_S7_EVIDENCE is set.
    #[inline]
    fn S7ScopeFn(&self, is_begin: bool) -> paint_artifact::s7_evidence::ScopeFnGuard {
        if !paint_artifact::s7_evidence::Enabled() {
            return paint_artifact::s7_evidence::ScopeFnGuard::new(is_begin, false);
        }
        paint_artifact::s7_evidence::ScopeFnGuard::new(is_begin, self.InDrawingRecorder())
    }

    pub fn BeginNode(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(true);
        let scopes = ObjectReplayScopes::Of(node);
        self.BeginGeometryWith(node, scopes);
        self.BeginEffectsWith(node, scopes);
        self.BeginEscapableGeometryWith(node, scopes, None);
    }

    pub fn BeginGeometry(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(true);
        self.BeginGeometryWith(node, ObjectReplayScopes::Of(node));
    }

    fn BeginGeometryWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        // Most nodes own none of these PrePaint-resolved scopes; read the
        // node's own flags before any fragment/source query (the conditions
        // below are pure, so testing them first keeps the same result).
        // The transform scope stays on the walk's flat matrices: the leading
        // SVG container matrix of an SVG child has no slot of its own, and a
        // PaintOffsetTranslation slot holds the property-space matrix.
        if !node.applies_transform()
            && !(node.applies_root_clip() && node.root_clip().is_some())
            && !scopes.clip_path
        {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.ViewEstablishesPaintState()
            || (!fragment.paint.HasSource() && !fragment.paint.IsTextCombine())
        {
            return;
        }
        if node.applies_transform() {
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
            for transform in node.local_transforms() {
                let mut item = DisplayItem {
                    r#type: DisplayItemType::kConcat,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                };
                item.transform = *transform;
                self.Append(item, node);
            }
        }
        if node.applies_root_clip() {
            if let Some(root_clip) = node.root_clip() {
                self.Append(
                    DisplayItem {
                        r#type: DisplayItemType::kSave,
                        phase: PaintPhase::kForeground,
                        node_id: fragment.ViewNodeId(),
                        ..Default::default()
                    },
                    node,
                );
                self.Append(
                    DisplayItem {
                        r#type: DisplayItemType::kClipRect,
                        phase: PaintPhase::kForeground,
                        node_id: fragment.ViewNodeId(),
                        rect: root_clip,
                        // paint_chunks_to_cc_layer.cc:589-595: property clips
                        // use AA for both plain and rounded rectangles.
                        antialias: true,
                        ..Default::default()
                    },
                    node,
                );
            }
        }
        if scopes.clip_path {
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
            // Source: paint_chunks_to_cc_layer.cc:589-604 (StartClip). The
            // ClipPathClip node's PaintClipRect (the clip path's bounding box,
            // paint_property_tree_builder.cc:2863-2866) is applied as its own
            // anti-aliased rect clip before the ClipPathOp. The flat replay
            // stream (document-image records, direct raster) must clip with
            // the same two ops PaintChunksToCcLayer emits for the layer, or
            // edges shared by the path and its bounds get a different
            // coverage than the composited inline content.
            let (clip_rect, clip_radii, has_clip_path) = node.local_clip_path_clip();
            if let Some(rect) = clip_rect {
                self.Append(
                    DisplayItem {
                        r#type: if clip_radii.HasRadius() {
                            DisplayItemType::kClipRoundedRect
                        } else {
                            DisplayItemType::kClipRect
                        },
                        phase: PaintPhase::kForeground,
                        node_id: fragment.ViewNodeId(),
                        rect,
                        corner_radius: UniformCornerRadius(&clip_radii),
                        corner_radii: clip_radii,
                        antialias: true,
                        ..Default::default()
                    },
                    node,
                );
            }
            if !has_clip_path {
                // A ClipPathClip without a path (Chromium's PathToRRect form,
                // paint_property_tree_builder.cc:2867-2869) clips with its
                // paint clip rect alone.
                return;
            }
            let mut item = DisplayItem {
                r#type: DisplayItemType::kClipPath,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                antialias: true,
                ..Default::default()
            };
            // The flat path keeps the builder's authored commands: the
            // ClipPathClip node holds their property-space PaintPath.
            item.path = node.local_clip_path().to_vec();
            item.even_odd = node.clip_path_even_odd();
            self.Append(item, node);
        }
    }

    pub fn BeginEscapableGeometry(
        &mut self,
        node: PaintObject<'_, '_>,
        clip_override: Option<PaintRect>,
    ) {
        let _s7 = self.S7ScopeFn(true);
        self.BeginEscapableGeometryWith(node, ObjectReplayScopes::Of(node), clip_override);
    }

    /// OverflowClip and its preceding InnerBorderRadiusClip, read from the
    /// ObjectPaintProperties slots (fragment_data.cc:111-121 ContentsClip).
    fn OverflowClipScope(
        node: PaintObject<'_, '_>,
    ) -> Option<(Option<(PaintRect, PaintCornerRadii)>, PaintRect, PaintCornerRadii)> {
        if node.FragmentData().is_none() {
            if !node.applies_overflow_clip() {
                return None;
            }
            let local_clip = node.local_clip()?;
            return Some((
                node.local_inner_border_radius_clip()
                    .map(|inner| (inner, node.local_inner_border_radius_radii())),
                local_clip,
                node.local_clip_radii(),
            ));
        }
        let properties = OwnPaintProperties(node)?;
        let overflow_clip = properties.OverflowClip()?;
        Some(paint_artifact::property_cell::with_access(|access| {
            let (local_clip, radii) = FlatClipRect(node, overflow_clip, access);
            (
                properties
                    .InnerBorderRadiusClip()
                    .map(|inner| FlatClipRect(node, inner, access)),
                local_clip,
                radii,
            )
        }))
    }

    fn BeginEscapableGeometryWith(
        &mut self,
        node: PaintObject<'_, '_>,
        scopes: ObjectReplayScopes,
        clip_override: Option<PaintRect>,
    ) {
        if !scopes.overflow_clip {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.paint.HasSource() || !fragment.ViewEstablishesPaintState() {
            return;
        }
        let (inner_border_radius_clip, local_clip, local_clip_radii) =
            Self::OverflowClipScope(node).expect("overflow clip checked above");
        self.Append(
            DisplayItem {
                r#type: DisplayItemType::kSave,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            node,
        );
        if clip_override.is_none() {
            if let Some((inner_clip, inner_radii)) = inner_border_radius_clip {
                self.Append(
                    DisplayItem {
                        r#type: if inner_radii.HasRadius() {
                            DisplayItemType::kClipRoundedRect
                        } else {
                            DisplayItemType::kClipRect
                        },
                        phase: PaintPhase::kForeground,
                        node_id: fragment.ViewNodeId(),
                        rect: inner_clip,
                        corner_radius: UniformCornerRadius(&inner_radii),
                        corner_radii: inner_radii,
                        antialias: true,
                        ..Default::default()
                    },
                    node,
                );
            }
        }
        let clip = clip_override.unwrap_or(local_clip);
        let mut radii = local_clip_radii;
        if clip_override.is_some() && local_clip.width > 0.0 && local_clip.height > 0.0 {
            let scale_x = clip.width / local_clip.width;
            let scale_y = clip.height / local_clip.height;
            radii.top_left.x *= scale_x.abs();
            radii.top_left.y *= scale_y.abs();
            radii.top_right.x *= scale_x.abs();
            radii.top_right.y *= scale_y.abs();
            radii.bottom_right.x *= scale_x.abs();
            radii.bottom_right.y *= scale_y.abs();
            radii.bottom_left.x *= scale_x.abs();
            radii.bottom_left.y *= scale_y.abs();
        }
        let has_radius = radii.HasRadius();
        self.Append(
            DisplayItem {
                r#type: if has_radius {
                    DisplayItemType::kClipRoundedRect
                } else {
                    DisplayItemType::kClipRect
                },
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                rect: clip,
                corner_radius: UniformCornerRadius(&radii),
                corner_radii: radii,
                antialias: true,
                ..Default::default()
            },
            node,
        );
    }

    pub fn BeginEffects(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(true);
        self.BeginEffectsWith(node, ObjectReplayScopes::Of(node));
    }

    fn BeginEffectsWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        if !scopes.backdrop_filter
            && !scopes.blend
            && !scopes.opacity
            && !scopes.mask
            && !scopes.css_clip
            && !scopes.filter
        {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.paint.HasSource() || !fragment.ViewEstablishesPaintState() {
            return;
        }
        let Some(style) = fragment.Style() else {
            return;
        };
        if scopes.backdrop_filter && !scopes.blend && !scopes.opacity && !scopes.mask {
            // Backdrop execution belongs to the retained Effect node. This
            // redundant wrapper only keeps flat PaintRecord effect boundaries
            // aligned for PaintChunksToCcLayer lowering.
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayer,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
        }
        if scopes.blend {
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayerBlend,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    blend_mode: layout_style_paint::style_paint_values::BlendValue(
                        style.GetBlendMode(),
                    ),
                    opacity: if scopes.opacity {
                        StyleMaskAdjustedOpacity(style)
                    } else {
                        1.0
                    },
                    ..Default::default()
                },
                node,
            );
        }
        if scopes.opacity && !scopes.blend {
            // SkCanvas.h saveLayer bounds is optional. Chromium fills it from
            // all chunk drawable bounds after effect conversion (not this
            // owner's box). Until that union is available, omit the hint: a
            // scrolling child/OOF can extend beyond the owner, and SkCanvas's
            // current bounded device would otherwise discard real pixels.
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayerAlpha,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    opacity: StyleMaskAdjustedOpacity(style),
                    ..Default::default()
                },
                node,
            );
        }
        if scopes.mask {
            // Isolate the content Effect. Its mask is a later, independently
            // recorded source drawing under the child DstIn Mask effect.
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kSaveLayer,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
            // Match the content-only MaskClip before background recording,
            // independently of the later overflow/scroll geometry scopes.
            // The MaskClip slot holds the enclosing rect in property space;
            // the flat stream keeps the exact resolved source rectangle.
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kSave,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kClipRect,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    rect: node.ResolvedMaskClipRect().expect("resolved MaskClip"),
                    antialias: true,
                    ..Default::default()
                },
                node,
            );
        }
        self.BeginCssClipWith(node, scopes);
        if scopes.filter {
            let mut item = DisplayItem {
                r#type: DisplayItemType::kSaveLayerFilter,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            };
            // PaintLayer::UpdateCompositorFilterOperationsForFilter publishes
            // one canonical value on the Filter node. Flat PaintRecords retain
            // that value instead of asking Raster to rebuild authored filters.
            let filter = OwnPaintProperties(node)
                .and_then(ObjectPaintProperties::Filter)
                .unwrap_or_else(|| &LocalBorderBoxProperties(node).effect);
            item.canonical_filters = paint_artifact::property_cell::with_access(|access| {
                filter.state(access).filters.clone()
            });
            self.Append(item, node);
        }
    }

    pub fn EndNode(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(false);
        let scopes = ObjectReplayScopes::Of(node);
        self.EndEscapableGeometryWith(node, scopes);
        self.EndEffectsWith(node, scopes);
        self.EndGeometryWith(node, scopes);
    }

    pub fn EndFilter(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(false);
        self.EndFilterWith(node, ObjectReplayScopes::Of(node));
    }

    fn EndFilterWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        if !scopes.filter {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.paint.HasSource() || !fragment.ViewEstablishesPaintState() {
            return;
        }
        self.Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            node,
        );
    }

    pub fn EndMaskClip(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(false);
        self.EndMaskClipWith(node, ObjectReplayScopes::Of(node));
    }

    fn EndMaskClipWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        if !scopes.mask {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if fragment.paint.HasSource() && fragment.ViewEstablishesPaintState() {
            // The mask source uses its original ancestor clip, not MaskClip.
            self.Append(
                DisplayItem {
                    r#type: DisplayItemType::kRestore,
                    phase: PaintPhase::kForeground,
                    node_id: fragment.ViewNodeId(),
                    ..Default::default()
                },
                node,
            );
        }
    }

    pub fn EndEffects(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(false);
        self.EndEffectsWith(node, ObjectReplayScopes::Of(node));
    }

    fn EndEffectsWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        self.EndFilterWith(node, scopes);
        self.EndCssClipWith(node, scopes);
        self.EndMaskClipWith(node, scopes);
        self.EndEffectsAfterFilterWith(node, scopes);
    }

    pub fn BeginCssClip(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(true);
        self.BeginCssClipWith(node, ObjectReplayScopes::Of(node));
    }

    /// CssClip in the flat replay space (UpdateCssClip).
    fn CssClipRect(node: PaintObject<'_, '_>) -> Option<PaintRect> {
        if node.FragmentData().is_none() {
            return node.local_css_clip();
        }
        let css_clip = OwnPaintProperties(node)?.CssClip()?;
        Some(paint_artifact::property_cell::with_access(|access| {
            FlatClipRect(node, css_clip, access).0
        }))
    }

    fn BeginCssClipWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        if !scopes.css_clip {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.paint.HasSource() || !fragment.ViewEstablishesPaintState() {
            return;
        }
        let rect = Self::CssClipRect(node).expect("CSS clip checked above");
        self.Append(
            DisplayItem {
                r#type: DisplayItemType::kSave,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            node,
        );
        self.Append(
            DisplayItem {
                r#type: DisplayItemType::kClipRect,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                rect,
                antialias: true,
                ..Default::default()
            },
            node,
        );
    }

    pub fn EndCssClip(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(false);
        self.EndCssClipWith(node, ObjectReplayScopes::Of(node));
    }

    fn EndCssClipWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        if !scopes.css_clip {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.paint.HasSource() || !fragment.ViewEstablishesPaintState() {
            return;
        }
        self.Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            node,
        );
    }

    pub fn EndEffectsAfterFilter(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(false);
        self.EndEffectsAfterFilterWith(node, ObjectReplayScopes::Of(node));
    }

    fn EndEffectsAfterFilterWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        if !scopes.mask && !scopes.opacity && !scopes.blend && !scopes.backdrop_filter {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.paint.HasSource() || !fragment.ViewEstablishesPaintState() {
            return;
        }
        let restore = DisplayItem {
            r#type: DisplayItemType::kRestore,
            phase: PaintPhase::kForeground,
            node_id: fragment.ViewNodeId(),
            ..Default::default()
        };
        if scopes.mask {
            self.Append(restore.clone(), node);
        }
        if scopes.opacity && !scopes.blend {
            self.Append(restore.clone(), node);
        }
        if scopes.blend {
            self.Append(restore.clone(), node);
        }
        if scopes.backdrop_filter && !scopes.blend && !scopes.opacity && !scopes.mask {
            self.Append(restore, node);
        }
    }

    pub fn EndGeometry(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(false);
        self.EndGeometryWith(node, ObjectReplayScopes::Of(node));
    }

    fn EndGeometryWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        if !scopes.clip_path && !node.applies_root_clip() && !node.applies_transform() {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.ViewEstablishesPaintState()
            || (!fragment.paint.HasSource() && !fragment.paint.IsTextCombine())
        {
            return;
        }
        let restore = DisplayItem {
            r#type: DisplayItemType::kRestore,
            phase: PaintPhase::kForeground,
            node_id: fragment.ViewNodeId(),
            ..Default::default()
        };
        if scopes.clip_path {
            self.Append(restore.clone(), node);
        }
        if node.applies_root_clip() {
            self.Append(restore.clone(), node);
        }
        if node.applies_transform() {
            self.Append(restore, node);
        }
    }

    pub fn EndEscapableGeometry(&mut self, node: PaintObject<'_, '_>) {
        let _s7 = self.S7ScopeFn(false);
        self.EndEscapableGeometryWith(node, ObjectReplayScopes::Of(node));
    }

    fn EndEscapableGeometryWith(&mut self, node: PaintObject<'_, '_>, scopes: ObjectReplayScopes) {
        if !scopes.overflow_clip {
            return;
        }
        let fragment = node
            .Fragment()
            .expect("PrePaint node must own a fragment");
        if !fragment.paint.HasSource() || !fragment.ViewEstablishesPaintState() {
            return;
        }
        self.Append(
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                phase: PaintPhase::kForeground,
                node_id: fragment.ViewNodeId(),
                ..Default::default()
            },
            node,
        );
    }
}

/// The ScopedPaintChunkProperties scopes keyed by a painted object
/// (scoped_paint_chunk_properties.h with the client and property state the
/// core/paint caller passes: the object's FragmentData
/// LocalBorderBoxProperties / ContentsProperties / Mask state, its
/// PaintLayer client, the caret clients). The scope itself is the
/// platform `paint_artifact::ScopedPaintChunkProperties`.
pub trait ObjectPaintChunkProperties<'c, 'o>: Sized {
    fn drag_caret(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        caret: crate::CaretPosition,
        node: PaintObject<'_, '_>,
    ) -> Self;
    fn caret(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        caret: crate::CaretPosition,
        node: PaintObject<'_, '_>,
    ) -> Self;
    fn layer(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) -> Self;
    fn mask(context: &'c std::cell::RefCell<PaintContext<'o>>, node: PaintObject<'_, '_>) -> Self;
    fn mask_with_type(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) -> Self;
    fn contents(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        phase: PaintPhase,
    ) -> Self;
    fn properties_only(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
    ) -> Self;
    fn text_combine_parent(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        phase: PaintPhase,
    ) -> Self;
    fn new(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) -> Self;
}

impl<'c, 'o> ObjectPaintChunkProperties<'c, 'o> for ScopedPaintChunkProperties<'c, PaintContext<'o>> {
    fn drag_caret(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        caret: crate::CaretPosition,
        node: PaintObject<'_, '_>,
    ) -> Self {
        node.Fragment().expect("drag caret fragment");
        let mut borrowed = context.borrow_mut();
        let previous = borrowed.chunk_properties();
        let mut properties = previous.clone();
        properties.clip = ContentsClip(node);
        borrowed.update_chunk_id_and_properties_raw(
            DisplayItemId {
                client_id: caret.display_item_client_id,
                r#type: DisplayItemIdType::kDragCaret,
                fragment: node.DisplayItemFragment(),
            },
            DisplayItemClientInfo {
                is_cacheable: caret.display_item_client_is_cacheable,
                invalidation_reason: Some(caret.display_item_client_invalidation_reason),
                is_just_created: caret.display_item_client_is_just_created,
            },
            properties,
        );
        drop(borrowed);
        Self::Adopt(context, Some(previous))
    }

    fn caret(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        caret: crate::CaretPosition,
        node: PaintObject<'_, '_>,
    ) -> Self {
        use paint_artifact::paint_property_tree::EffectPaintPropertyNode;
        node.Fragment().expect("caret fragment");
        let mut borrowed = context.borrow_mut();
        let previous = borrowed.chunk_properties();
        let mut properties = previous.clone();
        // BoxFragmentPainter::PaintCaretsIfNeeded applies OverflowClip while
        // retaining the border-box transform (not ScrollTranslation).
        properties.clip = ContentsClip(node);
        let id = borrowed.AllocatePropertyId();
        // FrameCaret::PaintCaret + CaretEffectNodeState, frame_caret.cc:86,282.
        properties.effect = std::sync::Arc::new(
            EffectPaintPropertyNode::new(Default::default(), id, paint_artifact::paint_property_tree::EffectPaintPropertyNodeState {
                compositor: Default::default(),
                backdrop_filter_bounds: None,
                self_or_ancestor_participates_in_view_transition: false,
                parent: Some(previous.effect.clone()),
                local_transform_space: previous.transform.clone(),
                output_clip: None,
                filter_reference_box: None,
                filter_viewport: None,
                filter_space_origin: Offset::default(),
                filter_reference_scale: 1.0,
                opacity: if caret.visible { 1.0 } else { 0.001 },
                blend_mode: paint_input_types::paint_input::PaintBlendMode::kNormal,
                filters: Default::default(),
                backdrop_filters: Default::default(),
                backdrop_filter_has_reference: false,
                backdrop_filter_clip: None,
                isolates_blending: false,
                has_mask: false,
                is_mask: false,
                direct_compositing_reasons: foundation::CompositingReasons::FromReason(
                    foundation::CompositingReason::kActiveOpacityAnimation,
                ),
            })
            .with_filter_presence()
            .with_inherited_view_transition(),
        );
        borrowed.update_chunk_id_and_properties_raw(
            DisplayItemId {
                client_id: caret.display_item_client_id,
                r#type: DisplayItemIdType::kCaret,
                fragment: node.DisplayItemFragment(),
            },
            DisplayItemClientInfo {
                is_cacheable: caret.display_item_client_is_cacheable,
                invalidation_reason: Some(caret.display_item_client_invalidation_reason),
                is_just_created: caret.display_item_client_is_just_created,
            },
            properties,
        );
        drop(borrowed);
        Self::Adopt(context, Some(previous))
    }

    fn layer(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) -> Self {
        let fragment = node.Fragment().expect("paint layer fragment");
        let mut borrowed = context.borrow_mut();
        let previous = if fragment.paint.PaintLayerClientId() != 0 {
            borrowed.replace_chunk_id_and_properties_raw(
                DisplayItemId {
                    client_id: fragment.paint.PaintLayerClientId(),
                    r#type: item_type,
                    fragment: node.DisplayItemFragment(),
                },
                {
                        let state = fragment.paint.PaintLayerClientState();
                    DisplayItemClientInfo {
                        is_cacheable: state.is_cacheable,
                        invalidation_reason: state.invalidation_reason,
                        is_just_created: state.is_just_created,
                    }
                },
                LocalBorderBoxProperties(node).clone(),
            )
        } else {
            borrowed.replace_chunk_properties(LocalBorderBoxProperties(node).clone())
        };
        drop(borrowed);
        Self::Adopt(context, Some(previous))
    }

    fn mask(context: &'c std::cell::RefCell<PaintContext<'o>>, node: PaintObject<'_, '_>) -> Self {
        Self::mask_with_type(
            context,
            node,
            DisplayItemIdType::PaintPhaseToDrawingType(PaintPhase::kMask),
        )
    }

    fn mask_with_type(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) -> Self {
        let fragment = node.Fragment().expect("mask fragment");
        let properties = MaskProperties(node);
        let mut borrowed = context.borrow_mut();
        let layer_client = fragment.paint.PaintLayerClientId();
        let (client_id, client) = if layer_client != 0 {
            (
                layer_client,
                {
                        let state = fragment.paint.PaintLayerClientState();
                    DisplayItemClientInfo {
                        is_cacheable: state.is_cacheable,
                        invalidation_reason: state.invalidation_reason,
                        is_just_created: state.is_just_created,
                    }
                },
            )
        } else {
            // Standalone owners without a source PaintLayer use their real
            // drawing client. The recorder supplies the same legal fallback.
            (
                fragment.paint.DisplayItemClientId(),
                DisplayItemClientInfo::from_fragment(fragment),
            )
        };
        let previous = borrowed.replace_chunk_id_and_properties_raw(
            DisplayItemId {
                client_id,
                r#type: item_type,
                fragment: node.DisplayItemFragment(),
            },
            client,
            properties,
        );
        drop(borrowed);
        Self::Adopt(context, Some(previous))
    }

    fn contents(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        phase: PaintPhase,
    ) -> Self {
        let fragment = node.Fragment().expect("contents fragment");
        let previous = context.borrow_mut().replace_chunk_id_and_properties_raw(
            DisplayItemId {
                client_id: fragment.paint.DisplayItemClientId(),
                r#type: DisplayItemIdType::PaintPhaseToClipType(phase),
                fragment: node.DisplayItemFragment(),
            },
            DisplayItemClientInfo::from_fragment(fragment),
            ContentsProperties(node),
        );
        Self::Adopt(context, Some(previous))
    }

    fn properties_only(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
    ) -> Self {
        let mut borrowed = context.borrow_mut();
        // Entering and leaving a scope whose state already has these live
        // nodes changes neither the chunk id nor the current state
        // (PaintChunker::replace_properties / restore_properties keep both
        // for the same nodes), so the common case references nothing.
        if borrowed
            .CurrentPaintChunkProperties()
            .same_nodes(LocalBorderBoxProperties(node))
        {
            drop(borrowed);
            return Self::Adopt(context, None);
        }
        let previous = borrowed.replace_chunk_properties(LocalBorderBoxProperties(node).clone());
        drop(borrowed);
        Self::Adopt(context, Some(previous))
    }

    /// TextCombinePainter records parent decorations after the anonymous
    /// wrapper's scale/skew transform has been restored.  Mirror that canvas
    /// state in the paint chunk property tree as well.
    fn text_combine_parent(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        phase: PaintPhase,
    ) -> Self {
        let fragment = node.Fragment().expect("text combine fragment");
        let mut properties = LocalBorderBoxProperties(node).clone();
        properties.transform = paint_artifact::property_cell::with_access(|access| {
            properties.transform.Parent(access).cloned()
        })
        .expect("text combine transform must have a parent");
        let previous = context.borrow_mut().replace_chunk_id_and_properties_raw(
            DisplayItemId {
                client_id: fragment.paint.DisplayItemClientId(),
                r#type: DisplayItemIdType::PaintPhaseToDrawingType(phase),
                fragment: node.DisplayItemFragment(),
            },
            DisplayItemClientInfo::from_fragment(fragment),
            properties,
        );
        Self::Adopt(context, Some(previous))
    }

    fn new(
        context: &'c std::cell::RefCell<PaintContext<'o>>,
        node: PaintObject<'_, '_>,
        item_type: DisplayItemIdType,
    ) -> Self {
        let previous = context
            .borrow_mut()
            .replace_chunk_id_and_properties(node, item_type);
        Self::Adopt(context, Some(previous))
    }
}

#[cfg(test)]
mod opaque_record_tests {
    use super::*;
    use paint_input_types::layout_input_types::Color;
    use paint_input_types::paint_input::{PaintCornerRadii, PaintCornerRadius, PaintShader};
    use paint_artifact::PaintChunker;

    #[test]
    fn text_paint_timing_signal_honors_ignore_scope() {
        let mut output = PaintRecording::default();
        {
            let mut context = PaintContext::new(&mut output);
            context.SetTextPainted();
        }
        assert!(output.text_painted);

        let mut ignored = PaintRecording::default();
        {
            let _scope = crate::ignore_paint_timing_scope::IgnorePaintTimingScope::new();
            crate::ignore_paint_timing_scope::IgnorePaintTimingScope::IncrementIgnoreDepth();
            let mut context = PaintContext::new(&mut ignored);
            context.SetTextPainted();
        }
        assert!(!ignored.text_painted);
    }

    #[test]
    fn scoped_chunk_transform_changes_only_transform_and_restores_properties() {
        use crate::paint_property_tree::TransformPaintPropertyNode;

        let mut output = PaintRecording::default();
        let context = std::cell::RefCell::new(PaintContext::new(&mut output));
        let root = context.borrow().chunk_properties();
        let transform = std::sync::Arc::new(TransformPaintPropertyNode::new(Default::default(), 1, paint_artifact::paint_property_tree::TransformPaintPropertyNodeState {
            compositor: Default::default(),
            parent: Some(root.transform.clone()),
            matrix: Default::default(),
            origin: [0.0; 3],
            flattens_inherited_transform: false,
            rendering_context_id: 0,
            backface_visibility: Default::default(),
            scroll: None,
            scroll_parent_scroll_translation: None,
            sticky_constraint: None,
            direct_compositing_reasons: Default::default(),
        }));
        let id = DisplayItemId {
            client_id: 9,
            r#type: DisplayItemIdType::kLayerChunk,
            fragment: 2,
        };
        let client = DisplayItemClientInfo {
            is_cacheable: true,
            invalidation_reason: Some(foundation::PaintInvalidationReason::kNone),
            is_just_created: false,
        };
        {
            let _scope =
                ScopedPaintChunkProperties::transform(&context, transform.clone(), id, client);
            let current = context.borrow().chunk_properties();
            assert!(std::sync::Arc::ptr_eq(&current.transform, &transform));
            assert!(std::sync::Arc::ptr_eq(&current.clip, &root.clip));
            assert!(std::sync::Arc::ptr_eq(&current.effect, &root.effect));
        }
        let restored = context.borrow().chunk_properties();
        assert!(restored.same_nodes(&root));
    }

    #[test]
    fn drawing_cache_uses_display_item_client_validity() {
        let id = DisplayItemId {
            client_id: 9,
            r#type: DisplayItemIdType::kBoxDecorationBackground,
            fragment: 0,
        };
        let visual_rect = PaintRect {
            x: 10.0,
            y: 20.0,
            width: 30.0,
            height: 40.0,
        };
        let mut previous = PaintRecording::default();
        previous.items = Arc::new(vec![DisplayItem {
            r#type: DisplayItemType::kDrawRect,
            rect: visual_rect,
            ..Default::default()
        }]);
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
            record_rect_known_to_be_opaque: CalculateRectKnownToBeOpaqueForRecord(
                visual_rect,
                previous.items.as_slice(),
            ),
            record_background: DrawingBackgroundColor(id, visual_rect, previous.items.as_slice()),
            record_has_text: false,
            record_begin: 0,
            record_end: 1,
            record_source: None,
            scroll_translation: None,
        });
        let previous = Arc::new(previous);
        let client = DisplayItemClientInfo {
            invalidation_reason: Some(foundation::PaintInvalidationReason::kNone),
            is_cacheable: true,
            is_just_created: false,
        };

        let mut cached = PaintRecording::default();
        let mut context = PaintContext::WithEditingAndCache(
            &mut cached,
            Default::default(),
            Some(previous.clone()),
        );
        assert!(context.UseCachedDrawingWithClient(id, client, None));
        drop(context);
        assert_eq!(cached.display_items.get(&crate::artifact_access::artifact_access())[0].visual_rect, visual_rect);

        let mut invalid = PaintRecording::default();
        let mut context =
            PaintContext::WithEditingAndCache(&mut invalid, Default::default(), Some(previous));
        let invalid_client = DisplayItemClientInfo {
            invalidation_reason: Some(foundation::PaintInvalidationReason::kLayout),
            ..client
        };
        assert!(!context.UseCachedDrawingWithClient(id, invalid_client, None));
    }

    #[test]
    fn under_invalidation_cache_skipper_repaints_and_marks_new_items_uncacheable() {
        let mut output = PaintRecording::default();
        let mut context = PaintContext::new(&mut output);
        context.SetPaintUnderInvalidationCheckingForTesting(true);
        let client = DisplayItemClientInfo {
            invalidation_reason: Some(foundation::PaintInvalidationReason::kNone),
            is_cacheable: true,
            is_just_created: false,
        };
        let id = DisplayItemId {
            client_id: 7,
            r#type: DisplayItemIdType::PaintPhaseToDrawingType(PaintPhase::kForeground),
            fragment: 0,
        };
        assert!(!context.UseCachedDrawingWithClient(id, client, None));

        context.BeginSkippingCache();
        let skipped = context.ApplyCacheSkipping(client);
        assert!(!skipped.is_cacheable);
        assert_eq!(
            skipped.invalidation_reason,
            Some(foundation::PaintInvalidationReason::kUncacheable)
        );
        context.EndSkippingCache();
        assert!(context.ApplyCacheSkipping(client).is_cacheable);
    }

    #[test]
    fn bounded_opaque_record_proof_preserves_clips_rounding_and_uncovered_gaps() {
        let visual = PaintRect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        let solid = DisplayItem {
            rect: visual,
            color: Color {
                alpha: 1.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let clipped = vec![
            DisplayItem {
                r#type: DisplayItemType::kSave,
                ..Default::default()
            },
            DisplayItem {
                r#type: DisplayItemType::kClipRect,
                rect: PaintRect {
                    x: 10.2,
                    y: 15.2,
                    width: 30.6,
                    height: 40.6,
                },
                ..Default::default()
            },
            solid.clone(),
            DisplayItem {
                r#type: DisplayItemType::kRestore,
                ..Default::default()
            },
        ];
        let expected = PaintRect {
            x: 11.0,
            y: 16.0,
            width: 29.0,
            height: 39.0,
        };
        assert_eq!(
            CalculateRectKnownToBeOpaqueForRecord(visual, &clipped),
            expected
        );
        let radius = PaintCornerRadius { x: 10.0, y: 10.0 };
        let rounded = DisplayItem {
            r#type: DisplayItemType::kDrawRoundedRect,
            corner_radii: PaintCornerRadii {
                top_left: radius,
                top_right: radius,
                bottom_left: radius,
                bottom_right: radius,
            },
            ..solid.clone()
        };
        assert_eq!(
            CalculateRectKnownToBeOpaqueForRecord(visual, &[rounded]),
            PaintRect {
                x: 3.0,
                y: 3.0,
                width: 94.0,
                height: 94.0
            }
        );
        for unknown in [
            DisplayItem {
                color: Color {
                    alpha: 0.5,
                    ..Default::default()
                },
                ..solid.clone()
            },
            DisplayItem {
                paint_shader: Some(PaintShader::default()),
                ..solid.clone()
            },
            DisplayItem {
                r#type: DisplayItemType::kDrawImageRect,
                ..solid.clone()
            },
            DisplayItem {
                blend_mode: PaintBlendMode::kMultiply,
                ..solid.clone()
            },
        ] {
            assert!(CalculateRectKnownToBeOpaqueForRecord(visual, &[unknown]).is_empty());
        }
        let mut destroying = clipped;
        destroying.push(DisplayItem {
            r#type: DisplayItemType::kSaveLayerDstIn,
            ..Default::default()
        });
        assert!(!CalculateRectKnownToBeOpaqueForRecord(visual, &destroying).is_empty());
        assert!(!CalculateRectKnownToBeOpaqueForRecord(visual, &vec![solid.clone(); 8]).is_empty());
        assert!(!CalculateRectKnownToBeOpaqueForRecord(visual, &vec![solid.clone(); 9]).is_empty());
        let left = PaintRect {
            x: 0.0,
            y: 0.0,
            width: 10.0,
            height: 10.0,
        };
        let adjacent = PaintRect { x: 10.0, ..left };
        let separate = PaintRect { x: 20.0, ..left };
        assert_eq!(
            PaintRect::maximum_covered_rect(left, adjacent),
            PaintRect {
                width: 20.0,
                ..left
            }
        );
        assert_eq!(PaintRect::maximum_covered_rect(left, separate), left);
        let client = DisplayItemClientInfo {
            is_cacheable: true,
            invalidation_reason: Some(foundation::PaintInvalidationReason::kNone),
            is_just_created: false,
        };
        let mut chunker = PaintChunker::default();
        let mut chunks = Vec::new();
        for opaque in [left, adjacent, separate] {
            chunker.increment_display_item(
                &mut chunks,
                DisplayItemId::default(),
                client,
                visual,
                true,
                RasterEffectOutset::kNone,
                true,
                opaque,
            );
        }
        assert_eq!(chunks.len(), 1);
        assert_eq!(
            chunks[0].rect_known_to_be_opaque,
            PaintRect {
                width: 30.0,
                ..left
            }
        );
    }
}
