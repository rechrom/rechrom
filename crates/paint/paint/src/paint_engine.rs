#![allow(non_camel_case_types)]

//! Source paint display-list ABI. The entry point and private painters are
//! connected after their owning source files have been translated.

use std::sync::Arc;
pub(crate) mod engine_lifecycle;
pub mod drag_image;

// Immutable resource catalog retained by compositor PaintRecord leases.
pub use paint_input_types::PaintResources;
pub use paint_artifact::RasterEffectOutset;

pub use paint_input_types::paint_input::{
    PaintCornerRadii, PaintFilterOperation, PaintMaskComposite, PaintMaskMode, PaintShader,
    PaintShaderKind, SvgPatternCommand, SvgPatternData, SvgPatternImage, SvgStrokeLineCap,
    SvgStrokeLineJoin,
};

pub use paint_artifact::PaintPhase;

pub use paint_painter_base::PaintContext;
pub use paint_artifact::PaintOpType as DisplayItemType;

pub use paint_artifact::PaintRect;

pub use paint_painter_base::{CaretPosition, EditingPaintState};
pub use paint_artifact::{
    CaretGeometry, DecorationPaintPass, DisplayItem, DisplayItemList,
    DisplayMaskLayer, ForeignLayer, ForeignLayerDisplayItemData,
    ForeignLayerSize, NewForeignLayerDisplayItem, RecordForeignLayer, RecordedDisplayItem,
    RecordedDisplayItemKind, ScrollbarDisplayItemData,
};
use paint_artifact::{PaintControllerPersistentData, PaintRecording};

// Public producer analysis also serves canonical PaintRecords downstream.
pub use image_resource::{
    downcast_document_paint_record, ContainerKey as DocumentImageContainerKey,
    ImageDecodingMode as PaintImageDecodingMode, PaintImageAlphaType, PaintImageAnimationMetadata,
    PaintImageContent, PaintImageId as PaintImageResourceId,
    PaintImageMetadataUnavailable as ImageMetadataUnavailable,
};
pub use paint_input_types::layout_input::PaintImage as LayoutPaintImage;
pub use paint_artifact::drawing_display_item::CalculateRectKnownToBeOpaqueForRecord;

pub use crate::display_item_id::DisplayItemId as PaintChunkId;
pub use paint_artifact::{
    PaintChunk, PaintChunkBackgroundColorInfo, PaintChunkCompositorData, PaintChunks,
    PaintFrameToken, PaintHitTestData, PaintHitTestOpaqueness, PaintLayerSelectionData,
    PaintRegionCaptureData, PaintSelectionBound, PaintSelectionBoundType, PaintTrackedElementRect,
    PaintTrackedElementRects, PaintTrackedElementRelativeRect, PaintTrackedElementSubRect,
    PaintTrackedElementSubRectType,
};

pub use paint_artifact::{artifact_access, artifact_writer, ArtifactAccess, ArtifactAccessScope};
pub use crate::paint_commit::{
    DocumentPaintArtifactRecord, DocumentRecordArtifact, NewDocumentPaintArtifactRecord,
    PaintRecordForArtifact, PaintRecordForItem, ImageDependencyIndex, ImagePaintDependency, PaintArtifact,
    PaintCompositorViewport, PaintCompositorViewportMode, PaintOutput,
};
use paint_artifact::ResourceMutation;
#[cfg(test)]
use crate::paint_commit::DocumentImageContainerRecords as _;

#[cfg(test)]
#[test]
fn document_image_container_proof_uses_the_artifacts_own_catalog() {
    let mut requested = image_resource::ContainerKey::new(17, 17, 1.0, 2.0);
    requested.preferred_color_scheme_is_explicit = true;
    let initial = image_resource::ContainerKey::new(24, 24, 1.0, 2.0);
    let record = |key: &image_resource::ContainerKey| {
        Arc::new(NewDocumentPaintArtifactRecord(
            Arc::new(PaintArtifact::default()),
            image_resource::IntrinsicSize {
                width: key.width,
                height: key.height,
            },
            image_resource::IntrinsicSize {
                width: key.width,
                height: key.height,
            },
            key.clone(),
        )) as Arc<dyn image_resource::DocumentPaintRecord>
    };
    let mut artifact = PaintArtifact {
        items: std::sync::Arc::new(vec![DisplayItem {
            r#type: DisplayItemType::kDrawImageRect,
            resource_id: 7,
            document_image_container_key: Some(requested.clone()),
            ..Default::default()
        }].into()),
        resources: Some(Arc::new(PaintResources {
            images: vec![LayoutPaintImage {
                id: 7,
                document_container_key: Some(initial.clone()),
                content: PaintImageContent::Document(Arc::new(
                    image_resource::DocumentPaintContent::new(initial.clone(), record(&initial)),
                )),
                ..Default::default()
            }].into(),
            ..Default::default()
        })),
        ..Default::default()
    };
    assert!(!artifact.HasExactDocumentImageContainerRecords());

    let resources = Arc::make_mut(artifact.resources.as_mut().unwrap());
    Arc::make_mut(&mut resources.images)[0].content = PaintImageContent::Document(Arc::new(
        image_resource::DocumentPaintContent::new(requested.clone(), record(&requested)),
    ));
    assert!(artifact.HasExactDocumentImageContainerRecords());
}

#[cfg(test)]
#[test]
fn artifact_property_updates_share_ops_and_real_op_edits_isolate_old_frames() {
    let old = Arc::new(PaintArtifact {
        items: std::sync::Arc::new(vec![DisplayItem {
            r#type: DisplayItemType::kDrawRect,
            rect: PaintRect {
                x: 3.0,
                y: 4.0,
                width: 20.0,
                height: 10.0,
            },
            ..Default::default()
        }].into()),
        chunks: vec![PaintChunk::default()].into(),
        ..Default::default()
    });
    let mut scrolling = old.clone();
    let updated = Arc::make_mut(&mut scrolling);
    // This ownership test models a new property snapshot only; it invokes no
    // source identity, layout or recording algorithm.
    Arc::make_mut(&mut updated.chunks.make_mut()[0].properties.transform)
        .state_mut()
        .matrix
        .values[13] = -12.0;
    assert!(
        Arc::ptr_eq(&old.items, &scrolling.items),
        "property changes share the immutable PaintRecord operations"
    );
    assert!(old.display_items.PtrEq(&scrolling.display_items));
    assert!(
        !old.chunks.PtrEq(&scrolling.chunks),
        "only the changed chunk directory detaches"
    );
    let artifacts = artifact_access();
    paint_artifact::property_cell::with_access(|a| {
        assert_eq!(old.chunks.get(&artifacts)[0].properties.transform.Matrix(a).values[13], 0.0);
        assert_eq!(
            scrolling.chunks.get(&artifacts)[0].properties.transform.Matrix(a).values[13],
            -12.0
        );
    });
    drop(artifacts);
    Arc::make_mut(&mut Arc::make_mut(&mut scrolling).items)[0]
        .rect
        .x = 9.0;
    assert!(!Arc::ptr_eq(&old.items, &scrolling.items));
    assert_eq!(
        old.items[0].rect.x, 3.0,
        "a real operation edit leaves the old frame immutable"
    );
    assert_eq!(scrolling.items[0].rect.x, 9.0);
    assert_eq!(old.items.len(), scrolling.items.len());
}

#[cfg(test)]
#[test]
fn document_image_mutation_retains_recording_and_targets_its_client() {
    use image_resource::{ContainerKey, DocumentImageFrame, IntrinsicSize, PaintImageContent};
    let draw = DisplayItem {
        r#type: DisplayItemType::kDrawImageRect,
        resource_id: 7,
        rect: PaintRect {
            x: 32.0,
            y: 48.0,
            width: 80.0,
            height: 40.0,
        },
        ..Default::default()
    };
    let display = RecordedDisplayItem {
        is_cacheable: true,
        is_tombstone: false,
        paint_invalidation_reason: Some(foundation::PaintInvalidationReason::kNone),
        scrollbar: None,
        foreign_layer: None,
        kind: RecordedDisplayItemKind::Drawing,
        id: Default::default(),
        visual_rect: draw.rect,
        visual_rect_is_accurate: true,
        draws_content: true,
        raster_effect_outset: RasterEffectOutset::kNone,
        record_rect_known_to_be_opaque: PaintRect::default(),
        record_background: PaintChunkBackgroundColorInfo::default(),
        record_has_text: false,
        record_begin: 0,
        record_end: 1,
        record_source: None,
        scroll_translation: None,
    };
    let items = Arc::new(paint_artifact::DisplayItemBuffer::from(vec![draw]));
    let dependencies = Arc::new(ImageDependencyIndex::build(
        &items,
        std::slice::from_ref(&display),
        &[],
    ));
    let old_record: Arc<dyn image_resource::DocumentPaintRecord> = Arc::new(1u8);
    let resources = Arc::new(PaintResources {
        images: vec![paint_input_types::layout_input::PaintImage {
            id: 7,
            revision: 1,
            width: 80,
            height: 40,
            content: PaintImageContent::Document(Arc::new(
                image_resource::DocumentPaintContent::new(
                    ContainerKey::new(80, 40, 1.0, 1.0),
                    old_record,
                ),
            )),
            ..Default::default()
        }].into(),
        ..Default::default()
    });
    let old = Arc::new(PaintArtifact {
        items: items.clone(),
        display_items: vec![display].into(),
        resources: Some(resources),
        image_dependencies: dependencies,
        recording_revision: 99,
        ..Default::default()
    });
    let mut engine = PaintEngine::new();
    engine.persistent_data.CommitNewDisplayItems(old.clone());
    let next_record: Arc<dyn image_resource::DocumentPaintRecord> = Arc::new(2u8);
    let frame = Arc::new(DocumentImageFrame {
        animation_info: image_resource::PaintImageAnimationInfo::confirmed_static(),
        completion_state: image_resource::PaintImageCompletionState::Done,
        resource_id: 7,
        revision: 2,
        intrinsic_size: IntrinsicSize {
            width: 80,
            height: 40,
        },
        natural_sizing: None,
        container_key: ContainerKey::new(80, 40, 1.0, 1.0),
        record: next_record,
    });
    let result = engine
        .ApplyResourceMutation(ResourceMutation::ImageChanged {
            image_id: 7,
            revision: 2,
            frame: frame.clone(),
        })
        .unwrap();
    let next = engine.Artifact().unwrap();
    assert_eq!(result.damaged_records.len(), 1);
    assert_eq!(
        result.damaged_records[0].visual_rect,
        PaintRect {
            x: 32.0,
            y: 48.0,
            width: 80.0,
            height: 40.0
        }
    );
    assert!(Arc::ptr_eq(&old.items, &next.items));
    assert!(old.display_items.PtrEq(&next.display_items));
    assert!(old.chunks.PtrEq(&next.chunks));
    assert_eq!(old.recording_revision, next.recording_revision);
    assert_eq!(old.resources.as_ref().unwrap().images[0].revision, 1);
    assert_eq!(next.resources.as_ref().unwrap().images[0].revision, 2);
    let subsumed = engine
        .ApplyResourceMutation(ResourceMutation::ImageChanged {
            image_id: 7,
            revision: 2,
            frame,
        })
        .expect("the committed immutable revision subsumes its queued invalidation");
    assert!(subsumed.damaged_records.is_empty());
}
use crate::paint_layer_painter::PaintLayerPainter;
use crate::pre_paint_tree_walk::{PaintFragmentSource, PrePaintTreeWalk};
use std::cell::RefCell;
use std::collections::HashSet;
pub fn FragmentClientRectsByNode(
    root: layout::result::PaintFragmentCursor<'_>,
) -> std::collections::HashMap<u64, Vec<PaintRect>> {
    crate::client_rects::CollectFragmentClientRects(root)
}

fn ValidateReplayResources(resources: Option<&PaintResources>) {
    let Some(resources) = resources else {
        return;
    };
    if !resources.device_pixel_ratio.is_finite()
        || resources.device_pixel_ratio <= 0.0
        || !resources.layout_zoom_factor.is_finite()
        || resources.layout_zoom_factor <= 0.0
        || !resources.ArtifactToDeviceScale().is_finite()
    {
        panic!("PaintResources device and layout scales must be finite and positive");
    }
    if let Some(viewport) = resources.viewport {
        if viewport.size.width < 0 || viewport.size.height < 0 {
            panic!("PaintResources viewport size must be nonnegative");
        }
    }
    for font in &resources.fonts {
        if !font.bytes.has_face() {
            panic!("PaintResources font has no backing");
        }
    }
    let mut image_ids = HashSet::new();
    for image in resources.images.iter() {
        let width = image.width as usize;
        let height = image.height as usize;
        let dimensions_fit = width != 0 && height != 0 && width <= usize::MAX / 4 / height;
        let bitmap_valid = image
            .BitmapPixels()
            .is_none_or(|pixels| dimensions_fit && pixels.len() == width * height * 4);
        if image.id == 0
            || !image_ids.insert(image.id)
            || image.width == 0
            || image.height == 0
            || !image.resolution_scale.is_finite()
            || image.resolution_scale <= 0.0
            || !dimensions_fit
            || !bitmap_valid
        {
            panic!("PaintResources images must have unique ids and valid RGBA data");
        }
    }
}

/// Immediate lifecycle notifications at the owning PrePaint/Paint commit
/// points. The receiver has no DOM, Layout or rendering operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaintLifecyclePhase {
    InPrePaint,
    PrePaintClean,
    InPaint,
    PaintClean,
}
pub trait PaintLifecycleObserver {
    fn AdvanceTo(&self, phase: PaintLifecyclePhase);
    fn SetIntersectionObservationState(
        &self,
        state: dom_values::intersection_observation_state::IntersectionObservationState,
    );
}

/// Call-scoped borrow of the native same-Page child LocalFrameView. Layout
/// retains geometry and FragmentPaintData; Paint retains only opaque leases.
pub struct LocalFrameViewPaintInput<'a> {
    pub owner: layout::result::PaintFragmentCursor<'a>,
    /// The child LayoutView's borrowed root fragment.
    pub layout: &'a layout::result::LayoutPaintOutput<'a>,
    /// The child frame's Document, leased for the Update so its
    /// LayoutObjects read their nodes (LayoutObject::GetNode).
    pub dom: &'a layout::lifecycle::LayoutDocument,
    pub is_cross_origin_to_parent: bool,
    pub blocking_wheel_targets: Arc<[u64]>,
    pub lifecycle: &'a dyn PaintLifecycleObserver,
}

fn WalkPrePaint(
    pre_paint: &mut PrePaintTreeWalk,
    fragments: PaintFragmentSource<'_>,
    source_lease: layout::result::PaintFragmentLease,
) {
    // Chromium refreshes PaintLayer descendant-dependent flags immediately
    // before PrePaint. Doing this at Layout publication alone is too early:
    // later lifecycle work may dirty the layer tree before this walk.
    fragments.Cursor().UpdateRootLayerDescendantDependentFlags();
    let mut trace = browser_tracing::span("prepaint", "PrePaint.Walk");
    pre_paint.Walk(fragments, source_lease);
    let stats = pre_paint.stats;
    trace.set("computed_nodes", stats.computed_nodes as f64);
    trace.set("skipped_subtrees", stats.skipped_subtrees as f64);
    trace.set("invalidation_nodes", stats.invalidation_nodes as f64);
    trace.set("clean_visits", stats.clean_visits as f64);
    trace.set("direct_transform_updates", stats.direct_transform_updates as f64);
    trace.set("post_walk", stats.post_walk as u8 as f64);
    trace.set("inherited_properties", stats.inherited_properties as f64);
    // Why visited objects were built rather than advanced (CleanRejects) and
    // why visited children were not skipped (SkipRejects); a span keeps at
    // most 8 fields, so each breakdown is its own instant.
    let rejects = |names: [&'static str; 8], counts: [u32; 8]| -> [(&'static str, f64); 8] {
        std::array::from_fn(|index| (names[index], counts[index] as f64))
    };
    browser_tracing::instant(
        "prepaint",
        "PrePaint.CleanRejects",
        &rejects(prepaint::PRE_PAINT_CLEAN_REJECT_FIELDS, stats.clean_rejects),
    );
    browser_tracing::instant(
        "prepaint",
        "PrePaint.Forced",
        &[
            ("full_walk", stats.forced_full_walk as f64),
            ("first_visit", stats.forced_first_visit as f64),
            ("ancestor", stats.forced_ancestor as f64),
            ("context", stats.forced_context as f64),
            ("root", stats.forced_root as f64),
        ],
    );
    browser_tracing::instant(
        "prepaint",
        "PrePaint.SkipRejects",
        &rejects(prepaint::PRE_PAINT_SKIP_REJECT_FIELDS, stats.skip_rejects),
    );
    // Why rebuilt objects revisited their children: the count of child
    // context changes and the first changed object (its DOM node id).
    browser_tracing::instant(
        "prepaint",
        "PrePaint.ChildContextChange",
        &[
            ("changes", stats.child_context_changes as f64),
            ("first_node", stats.first_child_context_change_node as f64),
        ],
    );
    let ms = |ns: u64| ns as f64 / 1e6;
    browser_tracing::instant(
        "prepaint",
        "PrePaint.NodeProfile",
        &[
            ("admission_ms", ms(stats.profile_admission_ns)),
            ("build_ms", ms(stats.profile_build_ns)),
            ("invalidation_ms", ms(stats.profile_invalidation_ns)),
            ("children_setup_ms", ms(stats.profile_children_setup_ns)),
            ("child_loop_ms", ms(stats.profile_child_loop_ns)),
            ("tail_ms", ms(stats.profile_tail_ns)),
        ],
    );
}

/// S7.0 evidence (S7 local-space design, section 4 counter 2): one
/// recording's paint-time counters as `Paint.S7.*` instants. Nothing is read
/// or emitted unless RECHROM_TRACE_S7_EVIDENCE is set.
fn EmitS7PaintEvidence() {
    let Some(evidence) = paint_artifact::s7_evidence::Take() else {
        return;
    };
    browser_tracing::instant(
        "paint_record",
        "Paint.S7.Evidence",
        &[("non_drawing_outside_recorder", evidence.non_drawing_appends as f64)],
    );
    // One instant per non-drawing Append call site; the text is `file:line`.
    for (site, count) in &evidence.non_drawing_append_sites {
        browser_tracing::instant_with_text(
            "paint_record",
            "Paint.S7.NonDrawingAppendSite",
            &format!("{}:{}", site.file(), site.line()),
            &[("count", *count as f64)],
        );
    }
}

/// A completed resident PrePaint pass. This token carries the same layout
/// lifetime/identity lease; it contains no copied fragment or Paint tree.
/// It stays inside the engine: the Update that continues a rendering update
/// stopped after ExecuteAllPendingUpdates continues it.
struct PreparedPrePaint {
    source: layout::result::PaintFragmentLease,
}

/// Paint-property values admitted by Blink's deferred transform/opacity
/// update path. The nodes retain their canonical property identity; this is
/// not a copied compositor tree or a replacement PaintArtifact.
#[derive(Clone, Debug, Default)]
pub struct CompositedAnimationPropertyUpdate {
    pub transforms: Vec<Arc<paint_artifact::paint_property_tree::TransformPaintPropertyNode>>,
    pub effects: Vec<Arc<paint_artifact::paint_property_tree::EffectPaintPropertyNode>>,
    pub bindings: Vec<prepaint::CompositedAnimationPropertyBinding>,
}

/// The local border box transform and effect an animated object applies
/// itself, read from its FragmentData (fragment_data.h:104-110,137-142):
/// the transform when one of the object's own ObjectPaintProperties
/// transform slots is its LocalBorderBoxProperties transform, and the
/// effect when its own Effect node carries a non-unit opacity (the
/// opacity Effect, object_paint_properties.h:511-523). These are the
/// PaintTreeNode `applies_transform` / `applies_opacity` facts derived from
/// the slots instead of the node copies.
fn OwnAnimatedPropertyStarts(
    data: &prepaint::fragment_data::PrePaintFragmentData,
) -> (
    Option<Arc<paint_artifact::paint_property_tree::TransformPaintPropertyNode>>,
    Option<Arc<paint_artifact::paint_property_tree::EffectPaintPropertyNode>>,
) {
    let (Some(properties), Some(state)) =
        (data.PaintProperties(), data.LocalBorderBoxPropertiesRef())
    else {
        return (None, None);
    };
    let transform = properties
        .ForTransformNodes(|node| Arc::ptr_eq(node, &state.transform))
        .then(|| state.transform.clone());
    let effect = properties
        .Effect()
        .is_some_and(|effect| {
            paint_artifact::property_cell::with_access(|a| effect.state(a).opacity != 1.0)
        })
        .then(|| state.effect.clone());
    (transform, effect)
}

fn CollectCompositedAnimationPropertyUpdate(
    pre_paint: &PrePaintTreeWalk,
    root: layout::result::PaintFragmentCursor<'_>,
    targeted_nodes: &[u64],
) -> Option<CompositedAnimationPropertyUpdate> {
    use paint_artifact::paint_property_tree::{
        EffectPaintPropertyNode, PaintPropertyChangeType, TransformPaintPropertyNode,
    };
    use std::collections::HashSet;

    #[derive(Default)]
    struct Collector {
        valid: bool,
        rejection: u8,
        rejected_change: PaintPropertyChangeType,
        matched_targets: HashSet<u64>,
        transforms: Vec<Arc<TransformPaintPropertyNode>>,
        effects: Vec<Arc<EffectPaintPropertyNode>>,
        bindings: Vec<prepaint::CompositedAnimationPropertyBinding>,
        seen_transforms: HashSet<usize>,
        seen_effects: HashSet<usize>,
        seen_transform_bindings: HashSet<u64>,
        seen_effect_bindings: HashSet<u64>,
    }

    impl Collector {
        fn transform(
            &mut self,
            node_id: u64,
            cursor: layout::result::PaintFragmentCursor<'_>,
            node: &Arc<TransformPaintPropertyNode>,
        ) {
            if !self.valid
                || !self
                    .seen_transforms
                    .insert(Arc::as_ptr(&node.lifecycle.identity) as usize)
            {
                return;
            }
            let (active, element_id, has_direct_reasons, parent) =
                paint_artifact::property_cell::with_access(|a| {
                    let state = node.state(a);
                    (
                        state.HasActiveTransformAnimation(),
                        state.compositor.compositor_element_id,
                        state.HasDirectCompositingReasons(),
                        state.parent.clone(),
                    )
                });
            if active {
                let internal = element_id.GetInternalValue();
                if foundation::CompositorElementId::IsValidInternalValue(internal)
                    && self.seen_transform_bindings.insert(internal)
                {
                    self.bindings
                        .push(prepaint::CompositedAnimationPropertyBinding::Transform(
                            node_id, element_id, cursor,
                        ));
                }
                match paint_artifact::property_cell::with_access(|a| node.lifecycle.node_changed(a)) {
                    PaintPropertyChangeType::Unchanged => {}
                    PaintPropertyChangeType::ChangedOnlyCompositedValues => {
                        self.transforms.push(node.clone());
                    }
                    PaintPropertyChangeType::ChangedOnlySimpleValues if has_direct_reasons => {
                        self.transforms.push(node.clone());
                    }
                    change => {
                        self.valid = false;
                        self.rejection = 1;
                        self.rejected_change = change;
                    }
                }
            }
            if let Some(parent) = &parent {
                self.transform(node_id, cursor, parent);
            }
        }

        fn effect(&mut self, node_id: u64, node: &Arc<EffectPaintPropertyNode>) {
            if !self.valid
                || !self
                    .seen_effects
                    .insert(Arc::as_ptr(&node.lifecycle.identity) as usize)
            {
                return;
            }
            let (active, element_id, has_direct_reasons, parent) =
                paint_artifact::property_cell::with_access(|a| {
                    let state = node.state(a);
                    (
                        state.HasActiveOpacityAnimation(),
                        state.compositor.compositor_element_id,
                        state.HasDirectCompositingReasons(),
                        state.parent.clone(),
                    )
                });
            if active {
                let internal = element_id.GetInternalValue();
                if foundation::CompositorElementId::IsValidInternalValue(internal)
                    && self.seen_effect_bindings.insert(internal)
                {
                    self.bindings
                        .push(prepaint::CompositedAnimationPropertyBinding {
                            node_id,
                            property: prepaint::CompositedAnimationProperty::Opacity,
                            element_id,
                            reference_box: None,
                        });
                }
                match paint_artifact::property_cell::with_access(|a| node.lifecycle.node_changed(a)) {
                    PaintPropertyChangeType::Unchanged
                    | PaintPropertyChangeType::ChangedOnlyCompositedValues => {}
                    PaintPropertyChangeType::ChangedOnlySimpleValues if has_direct_reasons => {
                        self.effects.push(node.clone());
                    }
                    change => {
                        self.valid = false;
                        self.rejection = 2;
                        self.rejected_change = change;
                    }
                }
            }
            if let Some(parent) = &parent {
                self.effect(node_id, parent);
            }
        }

        /// One walked occurrence of a targeted object: only the local slots
        /// it applies, its FragmentData's ObjectPaintProperties
        /// (fragment_data.h:104-110; object_paint_properties.h:503-523
        /// update the object's own Transform and Effect nodes). Blink's
        /// pending sets contain LayoutObjects, not every property ancestor
        /// reachable through their state.
        fn occurrence(
            &mut self,
            node_id: u64,
            cursor: layout::result::PaintFragmentCursor<'_>,
            data: &prepaint::fragment_data::PrePaintFragmentData,
        ) {
            self.matched_targets.insert(node_id);
            let (transform, effect) = OwnAnimatedPropertyStarts(data);
            if let Some(transform) = &transform {
                self.transform(node_id, cursor, transform);
            }
            if let Some(effect) = &effect {
                self.effect(node_id, effect);
            }
        }
    }

    let targeted_nodes = targeted_nodes.iter().copied().collect::<HashSet<_>>();
    let mut collector = Collector {
        valid: true,
        ..Default::default()
    };
    pre_paint.VisitWalkedOccurrences(root, &mut |cursor, data| {
        let node_id = cursor.PaintData().ViewNodeId();
        if targeted_nodes.contains(&node_id) {
            collector.occurrence(node_id, cursor, data);
        }
    });
    if collector.matched_targets.len() != targeted_nodes.len() {
        collector.valid = false;
        collector.rejection = 3;
    }
    let mut trace =
        browser_tracing::span("prepaint", "PrePaint.CompositedAnimationPropertyAdmission");
    trace.set("admitted", collector.valid as u8 as f64);
    trace.set("rejection", collector.rejection as f64);
    trace.set("rejected_change", collector.rejected_change as u8 as f64);
    trace.set("targeted_nodes", targeted_nodes.len() as f64);
    trace.set("matched_targets", collector.matched_targets.len() as f64);
    trace.set("transform_updates", collector.transforms.len() as f64);
    trace.set("effect_updates", collector.effects.len() as f64);
    (collector.valid
        && (!collector.transforms.is_empty()
            || !collector.effects.is_empty()
            || !collector.bindings.is_empty()))
    .then_some(CompositedAnimationPropertyUpdate {
        transforms: collector.transforms,
        effects: collector.effects,
        bindings: collector.bindings,
    })
}

fn RecordPaint(
    owner: &memory_allocator::MemoryAllocator,
    pre_paint: &mut PrePaintTreeWalk,
    fragments: PaintFragmentSource<'_>,
    source_lease: layout::result::PaintFragmentLease,
    editing: EditingPaintState,
    previous: Option<Arc<PaintArtifact>>,
    previous_subsequences: paint_artifact::SubsequencesData,
    foreign_layers: &foundation::TrustedIdentityHashMap<u64, Arc<dyn ForeignLayer>>,
    lifecycle: Option<&dyn PaintLifecycleObserver>,
    prepared: Option<PreparedPrePaint>,
    reuse_admissible: bool,
    frame_resources: &mut FrameResourceOverride,
    painters: &paint_painter_base::PainterRegistry,
    layout_output: &layout::result::LayoutPaintOutput<'_>,
    highlight: Option<&mut crate::link_highlight_impl::LinkHighlightImpl>,
    caret_effect: &paint_painter_base::paint_context::CaretEffectNode,
) -> (
    Option<PaintRecording>,
    paint_artifact::SubsequencesData,
    crate::performance::PaintPerformanceSnapshot,
) {
    let mut trace = browser_tracing::span("paint", "Paint.RecordPaint");
    ValidateReplayResources(fragments.Cursor().DocumentResources().map(|resources| &**resources));
    if let Some(prepared) = prepared {
        assert!(
            prepared.source.PtrEq(&source_lease),
            "Paint uses the exact prepared Layout result"
        );
    } else {
        if let Some(lifecycle) = lifecycle {
            lifecycle.AdvanceTo(PaintLifecyclePhase::InPrePaint);
        }
        WalkPrePaint(pre_paint, fragments, source_lease);
        if let Some(lifecycle) = lifecycle {
            lifecycle.SetIntersectionObservationState(pre_paint.IntersectionObservationState());
            lifecycle.AdvanceTo(PaintLifecyclePhase::PrePaintClean);
        }
    }
    if let Some(lifecycle) = lifecycle {
        lifecycle.AdvanceTo(PaintLifecyclePhase::InPaint);
    }
    let mut output = PaintRecording::new_in(owner.clone());

    output.compositor_viewport = pre_paint.ExportCompositorViewport(&fragments);
    output.resources = fragments.Cursor().DocumentResources().cloned();
    // Same-Page LocalFrames record into this controller. Their immutable
    // resource identities therefore enter its single artifact catalog too;
    // encoded pixels, decoded frames and font bytes remain shared owners.
    for view in pre_paint.LocalFrameViews() {
        let root = view.Root();
        let Some(resources) = root.DocumentResources() else {
            continue;
        };
        ValidateReplayResources(Some(resources));
        if let Some(catalog) = output.resources.as_mut() {
            if Arc::ptr_eq(catalog, resources) {
                continue;
            }
            let catalog = Arc::make_mut(catalog);
            if !catalog.fonts.ptr_eq(&resources.fonts) {
                for face in &resources.fonts {
                    if !catalog.fonts.contains(face) {
                        catalog.fonts.push(face.clone());
                    }
                }
            }
            // The catalogs are shared immutable slices; append the missing
            // entries in one rebuild instead of growing them in place.
            let mut added_images: Vec<image_resource::PaintImage> = Vec::new();
            for image in resources.images.iter() {
                if let Some(existing) = catalog
                    .images
                    .iter()
                    .chain(added_images.iter())
                    .find(|existing| existing.id == image.id)
                {
                    assert_eq!(
                        existing.revision, image.revision,
                        "shared PaintImage identity must have one revision"
                    );
                } else {
                    added_images.push(image.clone());
                }
            }
            if !added_images.is_empty() {
                catalog.images = catalog.images.iter().cloned().chain(added_images).collect();
            }
            let mut added_canvases: Vec<canvas::CanvasPaintResource> = Vec::new();
            for canvas in resources.canvases.iter() {
                if !catalog
                    .canvases
                    .iter()
                    .chain(added_canvases.iter())
                    .any(|existing| existing.resource_id == canvas.resource_id)
                {
                    added_canvases.push(canvas.clone());
                }
            }
            if !added_canvases.is_empty() {
                catalog.canvases = catalog
                    .canvases
                    .iter()
                    .cloned()
                    .chain(added_canvases)
                    .collect();
            }
        } else {
            output.resources = Some(resources.clone());
        }
    }
    // LocalFrameView's base background facts, which Paint owns
    // (PaintMutation::SetBaseBackgroundColor), on the published catalog.
    output.resources = frame_resources.Apply(output.resources.take());
    // cpp: third_party/blink/renderer/core/frame/local_frame_view.cc:3183-3226
    //      LocalFrameView::PaintTree creates a PaintController and walks the
    //      paint tree only when the LayoutView layer
    //      SelfOrDescendantNeedsRepaint(); otherwise the persistent data keeps
    //      the previous PaintArtifact. Live property nodes already carry this
    //      PrePaint's values, so a property-only frame records nothing.
    if previous.as_ref().is_some_and(|previous| {
        reuse_admissible
            && !pre_paint.RootNeedsRepaint(fragments.Cursor())
            && previous.compositor_viewport == output.compositor_viewport
            && match (&previous.resources, &output.resources) {
                (None, None) => true,
                (Some(left), Some(right)) => Arc::ptr_eq(left, right),
                _ => false,
            }
    }) {
        trace.set("reused_artifact", 1.0);
        pre_paint.CommitWalk();
        // No PaintController ran, so nothing is committed: the persistent
        // data keeps the very same artifact object (`None` here), which is
        // what RasterInvalidator's identity check relies on
        // (raster_invalidator.cc:293-301) and what keeps the shared artifact
        // free of any per-frame write.
        return (
            None,
            previous_subsequences,
            crate::performance::PaintPerformanceSnapshot {
                prepaint: pre_paint.stats,
                ..Default::default()
            },
        );
    }
    let caret_geometry = editing.caret.and_then(|state| {
        state
            .native
            .map(|native| (native.local_rect(), native.shape))
    });
    let drag_caret_geometry = editing
        .drag_caret
        .and_then(|state| state.native.map(|native| native.local_rect()));
    let mut paint_context = PaintContext::WithEditingAndPersistentCache(
        &mut output,
        editing,
        previous,
        previous_subsequences,
    );
    paint_context.BindForeignLayers(foreign_layers);
    paint_context.BindPainterRegistry(painters);
    paint_context.BindCaretEffect(caret_effect);
    paint_context.drag_caret_local_rect = drag_caret_geometry;
    // The documentElement's exact computed opacity is the document-global
    // Paint Timing fact used by every nested PaintLayerPainter scope
    // (paint_layer_painter.cc:338-348): its LayoutObject, the LayoutView's
    // child, `StyleRef().Opacity()`, read live.
    paint_context.SetDocumentElementIsInvisible(
        fragments
            .Cursor()
            .DocumentElementStyle()
            .is_some_and(|style| style.Opacity() == 0.0),
    );
    paint_context.BindPaintTimingRoot(paint_painter_base::paint_object::PaintObject::FromCursor(
        fragments.Cursor(),
        paint_painter_base::paint_object::PaintWalkContext::default(),
    ));
    if let Some((rect, shape)) = caret_geometry {
        paint_context.caret_local_rect = Some(rect);
        paint_context.caret_shape = Some(shape);
    }
    let context = RefCell::new(paint_context);
    context
        .borrow_mut()
        .SetNextPropertyId(pre_paint.next_property_id);
    // S7.0 evidence: count this recording only (EmitS7PaintEvidence).
    paint_artifact::s7_evidence::Reset();
    {
        // Traversal drives recording, so the enclosing duration belongs to
        // paint_walk. Recording work remains attributable to paint_record by
        // its crate symbols and the work-volume summary emitted below.
        let mut trace = browser_tracing::span("paint_walk", "PaintWalk.Traverse");
        {
            // LocalFrameView::PaintTree walks the live tree under the source
            // lease; painters read each fragment's LayoutObject directly.
            let _resident_sources = layout::result::ResidentPaintSourceScope::new();
            // FramePainter::Paint of the root LocalFrameView: its LayoutView
            // layer, the embedded same-Page frames through PrePaint's
            // LocalFrameViews.
            let frames: &dyn crate::paint_layer_painter::LocalFrameRoots = &*pre_paint;
            PaintLayerPainter::new(fragments.Cursor(), &context, Some(frames)).Paint();
            if let Some(highlight) = highlight {
                highlight.Paint(layout_output, &context);
            }
        }
        let walk = context.borrow().walk_metrics;
        trace.set("layers", walk.layer_visits as f64);
        trace.set("phase_visits", walk.phase_visits as f64);
        trace.set("skipped_hidden", walk.skipped_hidden as f64);
        trace.set("skipped_phase", walk.skipped_phase as f64);
        trace.set("subsequence_layers", walk.subsequence_layers as f64);
        trace.set("subsequence_needs_repaint", walk.subsequence_needs_repaint as f64);
    }
    // FrameCaret::PaintCaret (frame_caret.cc:281-293): an updated caret
    // effect node needs a full PaintArtifactCompositor update.
    if caret_effect.TakePaintArtifactCompositorNeedsUpdate() {
        pre_paint
            .property_node_store
            .SetPaintArtifactCompositorNeedsUpdate("caret_effect");
    }
    let subsequences = {
        let _trace = browser_tracing::span("paint_chunk", "PaintChunk.Finish");
        context.borrow_mut().Finish()
    };
    trace.set(
        "cached_display_items",
        context.borrow().CacheMetrics().reused as f64,
    );
    trace.set(
        "cache_candidates",
        context.borrow().CacheMetrics().candidates as f64,
    );
    trace.set(
        "cache_attempts",
        context.borrow().CacheMetrics().attempts as f64,
    );
    trace.set(
        "cache_rejected_uncacheable",
        context.borrow().CacheMetrics().rejected_uncacheable as f64,
    );
    trace.set(
        "cache_rejected_just_created",
        context.borrow().CacheMetrics().rejected_just_created as f64,
    );
    trace.set(
        "cache_rejected_invalid",
        context.borrow().CacheMetrics().rejected_invalid as f64,
    );
    trace.set(
        "cache_rejected_missing_id",
        context.borrow().CacheMetrics().rejected_missing_id as f64,
    );
    trace.set(
        "cache_rejected_missing_previous",
        context.borrow().CacheMetrics().rejected_missing_previous as f64,
    );
    let reuse = context.borrow().CacheMetrics();
    trace.set("recorded_drawings", reuse.recorded_drawings as f64);
    trace.set("recorded_scrollbars", reuse.recorded_scrollbars as f64);
    let walk = context.borrow().walk_metrics;
    browser_tracing::instant(
        "paint_reuse",
        "PaintReuse.Summary",
        &[
            ("candidates", reuse.candidates as f64),
            ("attempts", reuse.attempts as f64),
            ("reused", reuse.reused as f64),
            ("hit_rate", reuse.hit_rate()),
            ("invalid", reuse.rejected_invalid as f64),
            ("missing_id", reuse.rejected_missing_id as f64),
            ("missing_previous", reuse.rejected_missing_previous as f64),
        ],
    );
    browser_tracing::instant(
        "paint_reuse",
        "PaintReuse.Subsequences",
        &[
            ("attempts", reuse.subsequence_attempts as f64),
            ("hits", reuse.subsequence_hits as f64),
            ("rejected_client", reuse.subsequence_rejected_client as f64),
            ("missing_index", reuse.subsequence_rejected_missing_index as f64),
            ("tombstone", reuse.subsequence_rejected_tombstone as f64),
            ("invalid", reuse.subsequence_rejected_invalid as f64),
        ],
    );
    EmitS7PaintEvidence();
    drop(context);
    // Source: PaintController::CommitNewDisplayItems and
    // PaintController::AppendSubsequenceByMoving. Cached chunks and display
    // items keep references to the live ObjectPaintProperties nodes, which
    // PrePaint updated in place, so they observe current values and parents
    // without any rebinding.
    let (record, chunk) = {
        let access = artifact_access();
        (
            paint_artifact::PaintRecordMetrics {
                paint_ops: output.items.len(),
                display_items: output.display_items.get(&access).len(),
            },
            paint_artifact::MeasureChunks(
                output
                    .chunks
                    .get(&access)
                    .iter()
                    .map(|chunk| (chunk.begin_index, chunk.end_index)),
            ),
        )
    };
    browser_tracing::instant(
        "paint_record",
        "PaintRecord.Summary",
        &[
            ("paint_ops", record.paint_ops as f64),
            ("display_items", record.display_items as f64),
        ],
    );
    browser_tracing::instant(
        "paint_chunk",
        "PaintChunk.Summary",
        &[
            ("chunks", chunk.chunks as f64),
            ("display_items", chunk.display_items as f64),
            ("max_items", chunk.max_items_per_chunk as f64),
        ],
    );
    {
        let _trace = browser_tracing::span("paint_commit", "PaintCommit.BuildMetadata");
        crate::paint_commit::FinalizeArtifact(&mut output);
    }
    pre_paint.CommitWalk();
    trace.set("items", output.items.len() as f64);
    trace.set("display_items", record.display_items as f64);
    trace.set("chunks", chunk.chunks as f64);
    if browser_tracing::profile_input() {
        let stats = pre_paint.stats;
        eprintln!(
            "prepaint-update computed_nodes={} skipped_subtrees={} post_walk={}",
            stats.computed_nodes,
            stats.skipped_subtrees,
            stats.post_walk
        );
    }
    (
        Some(output),
        subsequences,
        crate::performance::PaintPerformanceSnapshot {
            prepaint: pre_paint.stats,
            walk,
            reuse,
            record,
            chunk,
            commit: Default::default(),
        },
    )
}

/// Resident paint facade. PrePaint's property ownership directory and the
/// committed artifact have independent lifetimes, like ObjectPaintProperties
/// and PaintControllerPersistentData in Blink. Completed nodes retain local
/// geometry plus the shared immutable Layout paint payload; no layout-root
/// owner or borrowed snapshot is retained.
pub struct PaintEngine {
    allocator: memory_allocator::MemoryAllocator,
    pre_paint: PrePaintTreeWalk,
    retained_scroll_state: Option<crate::scroll_paint_update::RetainedScrollPaintState>,
    retained_scroll_state_initialized: bool,
    persistent_data: PaintControllerPersistentData,
    performance: crate::performance::PaintPerformanceSnapshot,
    animation_targeted_nodes: Vec<u64>,
    foreign_layers: foundation::TrustedIdentityHashMap<u64, Arc<dyn ForeignLayer>>,
    changed_foreign_layers: Vec<u64>,
    link_highlight: Option<crate::link_highlight_impl::LinkHighlightImpl>,
    link_highlight_changed: bool,
    recorded_since_commit: bool,
    /// A PaintController cycle committed a new artifact since the last
    /// commit (`CommitPaint`). Chromium validates clients and clears
    /// `client_is_just_created` only at the end of such a cycle
    /// (PaintController::~PaintController, paint_controller.cc:127-143);
    /// a frame that reused the artifact writes nothing into it.
    repainted_since_commit: bool,
    /// `property_cell::PropertyChangeEpoch` when the current artifact object
    /// was published. A kept artifact is republished as a new header (every
    /// recording Arc shared) only when live property values changed since,
    /// so the compositor push still runs for them; otherwise it keeps its
    /// identity.
    published_property_epoch: u64,
    /// The editing state the current artifact was recorded with.
    last_editing: Option<EditingPaintState>,
    /// The PrePaint walk of an Update(Until::PaintRecorded) that stopped
    /// after ExecuteAllPendingUpdates so the embedder could push the directly
    /// updated values to PaintArtifactCompositor. Only the next Update, on
    /// the same Layout lease, continues it; any other Update and
    /// `CancelDeferredPropertyUpdates` discard it. A read-barrier
    /// Update(Until::PrePaint) never leaves one.
    retained_pre_paint: Option<PreparedPrePaint>,
    /// The pending set was executed by this rendering update
    /// (LocalFrameView::ExecuteAllPendingUpdates clears its pending sets,
    /// local_frame_view.cc:5498-5525); a continuation must not run it again.
    pending_updates_executed: bool,
    /// `PaintMutation::ScrollOffsetChanged`: the next Update first tries the
    /// direct scroll-translation update (paint_property_tree_builder.cc:
    /// 3769-3828). Consumed by that Update.
    scroll_offset_changed: bool,
    /// `PaintMutation::CompositorScrollOffsetChanged`: the scrollers whose
    /// offsets cc already applied. The next Update updates their scroll
    /// translations directly. Consumed by that Update.
    compositor_scrollers: Vec<layout::values::PendingScrollUpdate>,
    /// LocalFrameView's base background facts
    /// (`PaintMutation::SetBaseBackgroundColor`) applied to the document
    /// resources each recording publishes.
    frame_resources: FrameResourceOverride,
    /// The painter entry points (`CreatePainterRegistry`), filled once when
    /// the engine is built and bound into every recording's PaintContext.
    painters: crate::registry::PainterRegistry,
    /// FrameCaret::effect_, the caret's persistent effect node, lent to each
    /// recording (frame_caret.cc:67-72).
    caret_effect: paint_painter_base::paint_context::CaretEffectNode,
}

/// LocalFrameView::BaseBackgroundColor / ShouldPaintBaseBackgroundColor and
/// Settings::GetShouldClearDocumentBackground
/// (core/frame/local_frame_view.cc SetBaseBackgroundColor,
/// UpdateBaseBackgroundColorRecursively), set by the embedder through
/// `PaintMutation::SetBaseBackgroundColor`.
#[derive(Clone, Copy, PartialEq)]
struct BaseBackground {
    color: foundation::PaintColor,
    paints_opaque: bool,
    clear: bool,
}

/// The PaintResources a recording publishes are Layout's document resources
/// (the Document / LocalFrameView facts its typed doors carry) with
/// LocalFrameView's base background facts, which Paint owns. The merged
/// catalog is cached against Layout's catalog identity, so an unchanged
/// Layout catalog keeps the merged catalog's identity and the artifact-reuse
/// proof (`RecordPaint`) still holds.
#[derive(Default)]
struct FrameResourceOverride {
    base_background: Option<BaseBackground>,
    merged: Option<(Arc<PaintResources>, Arc<PaintResources>)>,
}

impl FrameResourceOverride {
    fn Apply(&mut self, resources: Option<Arc<PaintResources>>) -> Option<Arc<PaintResources>> {
        let (base, source) = match (self.base_background, &resources) {
            (Some(base), Some(source)) => (base, Arc::clone(source)),
            _ => return resources,
        };
        if source.base_background_color == base.color
            && source.paints_opaque_base_background == base.paints_opaque
            && source.should_clear_document_background == base.clear
        {
            return resources;
        }
        if let Some((cached_source, merged)) = &self.merged {
            if Arc::ptr_eq(cached_source, &source) {
                return Some(merged.clone());
            }
        }
        let mut next = PaintResources::clone(&source);
        next.base_background_color = base.color;
        next.paints_opaque_base_background = base.paints_opaque;
        next.should_clear_document_background = base.clear;
        let merged = Arc::new(next);
        self.merged = Some((source, merged.clone()));
        Some(merged)
    }
}

/// The painted Document's own lifecycle as the PrePaint/Paint phase
/// observer: PrePaint and Paint advance it themselves
/// (LocalFrameView::RunPrePaintLifecyclePhase / RunPaintLifecyclePhase,
/// local_frame_view.cc:2884-2937, 3137-3242), only through valid
/// transitions (DocumentLifecycle::TryAdvanceTo), so an isolated or
/// inactive Document keeps its state.
struct DocumentPaintLifecycle<'a>(&'a layout::lifecycle::DocumentLifecycle);

impl PaintLifecycleObserver for DocumentPaintLifecycle<'_> {
    fn AdvanceTo(&self, phase: PaintLifecyclePhase) {
        use layout::lifecycle::LifecycleState as State;
        self.0.TryAdvanceTo(match phase {
            PaintLifecyclePhase::InPrePaint => State::InPrePaint,
            PaintLifecyclePhase::PrePaintClean => State::PrePaintClean,
            PaintLifecyclePhase::InPaint => State::InPaint,
            PaintLifecyclePhase::PaintClean => State::PaintClean,
        });
    }
    // Blink keeps the IntersectionObservation state on LocalFrameView; no
    // reader consumes it here yet.
    fn SetIntersectionObservationState(
        &self,
        _: dom_values::intersection_observation_state::IntersectionObservationState,
    ) {
    }
}

/// CullRectUpdater's admission for a scroll-only update
/// ([`PaintEngine::ScrollCullRectAdmission`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollCullRectAdmission {
    /// Some scroller crossed CullRect::HasScrolledEnough's distance since its
    /// cull rect was last updated: its cull rect is refreshed and Paint
    /// re-records what the new rect admits.
    pub refresh_cull_rect: bool,
    /// Every scroller has a resident LayoutObject (Node::GetLayoutObject).
    pub all_resident: bool,
}

/// Whether `editing` paints what `last` painted. FrameCaret::
/// SetVisibleIfActive (frame_caret.cc:254-279) changes only the caret
/// effect's opacity, directly on the composited effect, and leaves the
/// caret's display item client valid: a visibility change alone is no paint
/// input. A caret that must repaint has its client invalidated
/// (SetNeedsNonCompositedPaintInvalidation), which the comparison sees.
fn SameEditingPaintInputs(last: &EditingPaintState, editing: &EditingPaintState) -> bool {
    let mut normalized = editing.clone();
    if let (Some(caret), Some(last_caret)) = (normalized.caret.as_mut(), last.caret.as_ref()) {
        if caret.display_item_client_invalidation_reason
            == foundation::PaintInvalidationReason::kNone
        {
            caret.visible = last_caret.visible;
        }
    }
    &normalized == last
}

impl Default for PaintEngine {
    fn default() -> Self {
        Self::new_in(Default::default())
    }
}

impl PaintEngine {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn new_in(allocator: memory_allocator::MemoryAllocator) -> Self {
        Self::with_registry_in(allocator, crate::registry::Full())
    }

    /// Bind the selected families for the lifetime of the engine. Construct
    /// directly so a restricted registry never references the full factory.
    pub fn with_registry_in(
        allocator: memory_allocator::MemoryAllocator,
        painters: crate::registry::PainterRegistry,
    ) -> Self {
        Self {
            pre_paint: PrePaintTreeWalk::new_in(allocator.child("PrePaint")),
            allocator,
            painters,
            retained_scroll_state: None,
            retained_scroll_state_initialized: false,
            persistent_data: Default::default(),
            performance: Default::default(),
            animation_targeted_nodes: Vec::new(),
            foreign_layers: Default::default(),
            changed_foreign_layers: Vec::new(),
            link_highlight: None,
            link_highlight_changed: false,
            recorded_since_commit: false,
            repainted_since_commit: false,
            published_property_epoch: 0,
            last_editing: None,
            retained_pre_paint: None,
            pending_updates_executed: false,
            scroll_offset_changed: false,
            compositor_scrollers: Vec::new(),
            frame_resources: Default::default(),
            caret_effect: Default::default(),
        }
    }

    pub fn ResetForDocument(&mut self) {
        *self = Self::with_registry_in(self.allocator.clone(), self.painters);
    }

    fn PaintInternal(
        &mut self,
        layout_output: &layout::result::LayoutPaintOutput<'_>,
        editing: EditingPaintState,
        lifecycle: Option<&dyn PaintLifecycleObserver>,
        document: Option<canvas::CanvasDocumentIdentity>,
        prepared: Option<PreparedPrePaint>,
    ) {
        let _trace = browser_tracing::span("paint", "PaintEngine.Paint");
        let layout_result = PaintFragmentSource::FromCursor(layout_output.PaintCursor());
        let source_lease = layout_output.PaintLease();
        let previous = self.persistent_data.GetPaintArtifact().cloned();
        let previous_subsequences = self.persistent_data.TakeSubsequences();
        // Inputs that reach the recording without a PaintLayer repaint bit:
        // the editing state, foreign layer bindings and embedded frames.
        // A second recording before the commit (the Until::PaintRecorded
        // document-image container re-recording) always records.
        let reuse_admissible = !self.link_highlight_changed
            && self.changed_foreign_layers.is_empty()
            && !self.recorded_since_commit
            && !self.pre_paint.HasLocalFrameViews()
            && self
                .last_editing
                .as_ref()
                .is_some_and(|last| SameEditingPaintInputs(last, &editing));
        self.last_editing = Some(editing.clone());
        self.link_highlight_changed = false;
        for node_id in self.changed_foreign_layers.drain(..) {
            layout_output.SetPaintingLayerNeedsRepaint(node_id);
        }
        self.recorded_since_commit = true;
        let (result, subsequences, performance) = RecordPaint(
            &self.allocator,
            &mut self.pre_paint,
            layout_result,
            source_lease,
            editing,
            previous,
            previous_subsequences,
            &self.foreign_layers,
            lifecycle,
            prepared,
            reuse_admissible,
            &mut self.frame_resources,
            &self.painters,
            layout_output,
            self.link_highlight.as_mut(),
            &self.caret_effect,
        );
        // This recording consumed every PrePaint walk so far; the retained
        // scroll path may again trust the live dirty bits against it.
        self.pre_paint.MarkPrePaintRecorded();
        // The retained scroll coverage was captured from FragmentData values
        // a visited object may have replaced.
        if self.pre_paint.stats.post_walk
            || self.pre_paint.stats.computed_nodes != 0
            || self.retained_scroll_state.is_none()
        {
            self.retained_scroll_state = None;
            self.retained_scroll_state_initialized = false;
        }
        self.performance = performance;
        let property_epoch = paint_artifact::property_cell::PropertyChangeEpoch();
        let property_values_changed =
            std::mem::replace(&mut self.published_property_epoch, property_epoch) != property_epoch;
        let artifact = match result {
            // PaintController::CommitNewDisplayItems: a new artifact object
            // replaces the current one (paint_controller.cc:84-91,823-848);
            // its clients are validated by the next commit (CommitPaint).
            Some(mut recording) => {
                recording.canvas_document = document;
                self.repainted_since_commit = true;
                crate::paint_commit::CommitArtifact(recording)
            }
            // LocalFrameView::PaintTree without a repaint keeps the current
            // artifact object (local_frame_view.cc:3185-3227), and nothing
            // is written into it. Chromium's PrePaint pushes changed live
            // property values to PAC directly; here they reach Layerize with
            // the next artifact push, which Page skips for an artifact object
            // it already pushed. So when live property values changed since
            // this object was published, republish the same recording under
            // a new header: a shallow clone sharing every recording Arc
            // (items, display items, chunks, resources), never a chunk copy.
            None => {
                let current = self
                    .persistent_data
                    .GetPaintArtifactMut()
                    .expect("artifact reuse requires a current artifact");
                if property_values_changed || current.canvas_document != document {
                    let mut header = PaintRecording::clone(&**current);
                    header.canvas_document = document;
                    *current = Arc::new(header);
                }
                current.clone()
            }
        };
        self.persistent_data
            .CommitNewDisplayItemsWithSubsequences(artifact, subsequences);
        if let Some(lifecycle) = lifecycle {
            lifecycle.AdvanceTo(PaintLifecyclePhase::PaintClean);
        }
    }
}

/// The DocumentLifecycle target of `PaintEngine::Update`, as
/// LocalFrameView::UpdateLifecyclePhases(target_state) takes it
/// (core/frame/local_frame_view.cc:2315-2430; UpdateLifecyclePhasesInternal
/// runs RunPrePaintLifecyclePhase at 2543 and RunPaintLifecyclePhase at
/// 2663).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Until {
    /// DocumentLifecycle::kPrePaintClean: RunPrePaintLifecyclePhase only
    /// (local_frame_view.cc:2884-2937), as
    /// UpdateAllLifecyclePhasesExceptPaint runs it for a synchronous
    /// geometry read. The walk is a read barrier: no later Update continues
    /// it, and it leaves the pending deferred updates to the rendering
    /// update.
    PrePaint,
    /// Rechrom gap, no DocumentLifecycle state of its own: kInPaint with the
    /// PaintController still open. PrePaint (unless retained) and
    /// PaintTree's recording run (local_frame_view.cc:3137-3219), but the
    /// recording is not committed. Page configures the SVG document-image
    /// containers this recording names
    /// (Page::ConfigurePaintDocumentImageContainers) and may record once
    /// more before the commit; committing in between would validate the
    /// first recording's clients and let the second one reuse display items
    /// that name the old container records. The next Update(Until::Paint)
    /// only commits the held recording.
    ///
    /// The Update that opens the held cycle starts PrePaint with
    /// LocalFrameView::ExecuteAllPendingUpdates (pre_paint_tree_walk.cc:109;
    /// local_frame_view.cc:5498-5525) when Paint holds pending deferred
    /// transform/opacity updates, a committed artifact and no child
    /// LocalFrameView. Blink pushes those values to
    /// PaintArtifactCompositor::DirectlyUpdate* inside PrePaint; here the
    /// embedder does, so this Update stops before recording and returns
    /// them in `composited_animation_update`. When the embedder rejects
    /// them, the next Update(PaintRecorded) continues this rendering update
    /// from the retained PrePaint. Otherwise every Update(PaintRecorded)
    /// records. A one-call Update(Until::Paint) cannot hand values out
    /// before its commit, so it leaves the pending set alone.
    PaintRecorded,
    /// DocumentLifecycle::kPaintClean: PrePaint, PaintTree and the end of
    /// the PaintController cycle (RunPaintLifecyclePhase,
    /// local_frame_view.cc:3220-3241; PaintController::~PaintController and
    /// CommitNewDisplayItems, paint_controller.cc:127-143). The result
    /// carries the committed `PaintOutput`.
    Paint,
}

/// Call-scoped borrowed input of `PaintEngine::Update`. Nothing is copied:
/// Paint walks the resident fragments and the child frames' owners in place.
pub struct PaintUpdateInput<'a, 'f> {
    /// The root LayoutView's borrowed root fragment
    /// (`LayoutEngine::GetLayoutResult`).
    pub layout: &'a layout::result::LayoutPaintOutput<'a>,
    /// The root LayoutView's Document. Update leases it, and the Document of
    /// every child view in `frames`, for the call: PrePaint and Paint run on
    /// the document's sequence inside LocalFrameView::UpdateLifecyclePhases
    /// (local_frame_view.cc:2315), where Blink's LayoutObject::GetNode reads
    /// the live node.
    pub dom: &'a layout::lifecycle::LayoutDocument,
    /// ForAllNonThrottledLocalFrameViews: the same-Page child
    /// LocalFrameViews this walk publishes and whose lifecycle it advances.
    /// `None` keeps the views the engine already holds and advances none.
    pub frames: Option<&'a [LocalFrameViewPaintInput<'f>]>,
    /// FrameSelection / DragCaret state recorded by Paint; unused by PrePaint.
    pub editing: EditingPaintState,
    pub lifecycle: Option<&'a dyn PaintLifecycleObserver>,
    pub document: Option<canvas::CanvasDocumentIdentity>,
}

/// What one `PaintEngine::Update` produced.
#[derive(Default)]
pub struct PaintUpdateResult {
    /// The committed output of Until::Paint; `None` when no commit ran (a
    /// lower target, or a scroll-only frame updated directly).
    pub output: Option<PaintOutput>,
    /// ExecuteAllPendingUpdates ran (see `Until::PaintRecorded`): the
    /// property nodes updated in place, for
    /// PaintArtifactCompositor::DirectlyUpdate*. Nothing was recorded.
    pub composited_animation_update: Option<CompositedAnimationPropertyUpdate>,
    /// `PaintMutation::ScrollOffsetChanged` was pending: the outcome of the
    /// direct scroll update. `Ok` means it was applied and nothing else ran.
    pub scroll_update: Option<
        Result<
            crate::scroll_paint_update::ScrollPropertyUpdate,
            crate::scroll_paint_update::ScrollPaintInvalidation,
        >,
    >,
    /// LayoutShiftTracker::NotifyPrePaintFinished's reports of the PrePaint
    /// walks this update ran (layout_shift_tracker.cc:537-592), one per
    /// walk and LocalFrameView that shifted (the local root's, then each
    /// child frame's by its owner client): the score and attributions the
    /// frame's LayoutShift entry carries once the Page adds the input facts.
    pub layout_shift: Vec<prepaint::layout_shift_tracker::LayoutShiftReport>,
}

impl PaintEngine {
    /// The committed PaintArtifact the persistent PaintController data owns
    /// (PaintControllerPersistentData::GetPaintArtifact,
    /// paint_controller.h:85-99), as LocalFrameView reads it
    /// (local_frame_view.cc:4399-4406).
    pub fn Artifact(&self) -> Option<&Arc<PaintArtifact>> {
        self.persistent_data.GetPaintArtifact()
    }

    /// Interaction's borrowed hit-test view of the live PrePaint state.
    pub fn Query(&self) -> crate::queries::PaintQuery<'_> {
        self
    }

    /// CullRectUpdater's decision for a scroll-only update of `scrollers`,
    /// whose resident PaintLayerScrollableAreas already took their offsets
    /// (core/paint/cull_rect_updater.cc; platform/graphics/paint/
    /// cull_rect.cc HasScrolledEnough): Chromium keeps a scroller's expanded
    /// cull rect until the scroll delta reaches the changed-enough distance,
    /// then refreshes it and repaints what it now admits. Each scroller is
    /// reached in O(1) through its own box (PaintLayerScrollableArea::
    /// FromNode); no fragment is walked. None without a resident
    /// LayoutView result. `document` is leased for the read.
    pub fn ScrollCullRectAdmission(
        &self,
        layout: &dyn layout::lifecycle::ILayoutEngine,
        document: &layout::lifecycle::LayoutDocument,
        scrollers: &[layout::values::PendingScrollUpdate],
    ) -> Option<ScrollCullRectAdmission> {
        let mut trace = browser_tracing::span("prepaint", "CullRectUpdater.ScrollAdmission");
        let _document_lease = layout::lifecycle::DocumentLease::new(document);
        let result = layout.GetLayoutResult()?;
        let scroll = layout.Scroll();
        let refresh_cull_rect = scrollers.iter().any(|update| {
            let id = update.node_id;
            let (Some(scroller), Some(offset)) =
                (result.ScrollerPaintCursor(id), scroll.ScrollOffset(id))
            else {
                return false;
            };
            prepaint::CullRectUpdater::HasScrolledEnough(
                &scroller,
                scroller.DocumentResources().map(|resources| &**resources),
                offset,
            )
        });
        let all_resident = scrollers.iter().all(|update| result.HasLayoutObjectForNode(update.node_id));
        trace.set("scrollers", scrollers.len() as f64);
        trace.set("changed_enough", refresh_cull_rect as u8 as f64);
        trace.set("all_resident", all_resident as u8 as f64);
        Some(ScrollCullRectAdmission {
            refresh_cull_rect,
            all_resident,
        })
    }

    pub fn GetPrePaintUpdateStats(&self) -> crate::pre_paint_tree_walk::PrePaintUpdateStats {
        self.pre_paint.stats
    }

    pub fn GetPerformanceSnapshot(&self) -> crate::performance::PaintPerformanceSnapshot {
        self.performance
    }

    /// LocalFrameView's pending deferred transform/opacity set
    /// (AddPending{Transform,Opacity}Update, local_frame_view.cc:5461-5487),
    /// scheduled through `PaintMutation::ScheduleDeferredPropertyUpdates` and
    /// executed by the rendering Update (`Until::PaintRecorded`).
    pub fn AnimationTargetedNodes(&self) -> &[u64] {
        &self.animation_targeted_nodes
    }

    /// The compositor element ids the committed PrePaint published for the
    /// animated transform/opacity property nodes of `node_ids`. Read after
    /// the Paint commit, as CompositorAnimations::StartAnimationOnCompositor
    /// reads the element id of the property node PrePaint created
    /// (PendingAnimations::Update runs after RunPaintLifecyclePhase).
    /// Each node's FragmentData is reached from its LayoutObject
    /// (`layout`'s resident result), as CompositorAnimations reads the
    /// animated element's own FragmentData; nothing walks the fragment tree.
    pub fn CompositedAnimationPropertyBindings(
        &self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        node_ids: &[u64],
    ) -> Vec<prepaint::CompositedAnimationPropertyBinding> {
        let _trace = browser_tracing::span("paint", "PaintEngine.CompositedAnimationBindings");
        let targets = node_ids
            .iter()
            .map(|&node_id| (node_id, layout.NodePaintCursor(node_id)))
            .collect::<Vec<_>>();
        self.pre_paint.CompositedAnimationPropertyBindings(&targets)
    }
}

impl PaintEngine {
    /// The one lifecycle door: run PrePaint and Paint up to `until`
    /// (LocalFrameView::UpdateLifecyclePhases, local_frame_view.cc:2315-2430;
    /// RunPrePaintLifecyclePhase 2884-2937; PaintTree 3137-3242).
    pub fn Update(&mut self, input: PaintUpdateInput<'_, '_>, until: Until) -> PaintUpdateResult {
        // PrePaint can allocate LayoutBoxRareData while saving previous
        // geometry. A caller painting a resident result directly may have
        // already left Layout's heap scope.
        let mut paint_scope = foundation::LayoutHeapScope::new();
        paint_scope.AllowUnchangedReuse();
        let PaintUpdateInput {
            layout,
            dom,
            frames,
            editing,
            lifecycle,
            document,
        } = input;
        let _document_lease = layout::lifecycle::DocumentLease::new(dom);
        // Without an embedder observer (R11: the observer is removed in wave
        // 2), PrePaint and Paint advance the painted Document's lifecycle
        // themselves.
        let document_lifecycle = DocumentPaintLifecycle(dom.Lifecycle());
        let lifecycle: Option<&dyn PaintLifecycleObserver> = match lifecycle {
            Some(observer) => Some(observer),
            None => Some(&document_lifecycle),
        };
        let _frame_document_leases = frames.map(|views| {
            views
                .iter()
                .map(|view| layout::lifecycle::DocumentLease::new(view.dom))
                .collect::<Vec<_>>()
        });
        let mut result = PaintUpdateResult::default();
        // Only the Update that immediately continues a rendering update
        // stopped after ExecuteAllPendingUpdates, on the same Layout lease,
        // may continue its PrePaint; any other call discards it.
        let retained = self
            .retained_pre_paint
            .take()
            .filter(|prepared| prepared.source.PtrEq(&layout.PaintLease()));
        let scroll_offset_changed = std::mem::take(&mut self.scroll_offset_changed);
        let compositor_scrollers = std::mem::take(&mut self.compositor_scrollers);
        match until {
            Until::PrePaint => {
                // A read barrier: the walk is not retained for a Paint.
                let _ = self.RunPrePaintLifecyclePhase(layout, frames, lifecycle, false, &mut result);
            }
            Until::PaintRecorded => {
                self.RunPaintLifecyclePhase(
                    layout,
                    frames,
                    editing,
                    lifecycle,
                    document,
                    retained,
                    scroll_offset_changed,
                    &compositor_scrollers,
                    true,
                    &mut result,
                );
            }
            Until::Paint => {
                // A recording held open by Update(Until::PaintRecorded) only
                // commits; otherwise run PrePaint and PaintTree first.
                let painted = self.recorded_since_commit
                    || self.RunPaintLifecyclePhase(
                        layout,
                        frames,
                        editing,
                        lifecycle,
                        document,
                        retained,
                        scroll_offset_changed,
                        &compositor_scrollers,
                        false,
                        &mut result,
                    );
                if painted {
                    result.output = Some(self.CommitPaint(layout, frames));
                }
            }
        }
        result.layout_shift = self.pre_paint.TakeLayoutShift();
        result
    }

    /// Whether LocalFrameView::ExecuteAllPendingUpdates starts this
    /// rendering update's PrePaint: the pending deferred transform/opacity
    /// set is non-empty and not yet executed, there is a committed artifact
    /// whose property nodes can be updated directly, and no child
    /// LocalFrameView takes part (the direct update covers the root frame's
    /// nodes only).
    fn ShouldExecutePendingUpdates(&self, frames: Option<&[LocalFrameViewPaintInput<'_>]>) -> bool {
        !self.animation_targeted_nodes.is_empty()
            && !self.pending_updates_executed
            && self.persistent_data.GetPaintArtifact().is_some()
            && frames.is_none_or(|views| views.is_empty())
    }

    /// RunPrePaintLifecyclePhase (local_frame_view.cc:2884-2937): PrePaint,
    /// starting with ExecuteAllPendingUpdates when `execute_pending_updates`,
    /// with the child LocalFrameViews published before the walk and advanced
    /// after it. Returns the walk for a Paint of the same rendering update;
    /// `None` when no walk ran.
    fn RunPrePaintLifecyclePhase(
        &mut self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        frames: Option<&[LocalFrameViewPaintInput<'_>]>,
        lifecycle: Option<&dyn PaintLifecycleObserver>,
        execute_pending_updates: bool,
        result: &mut PaintUpdateResult,
    ) -> Option<PreparedPrePaint> {
        if let Some(views) = frames {
            self.SetLocalFrameViews(views);
        }
        let _pre_paint = browser_tracing::timeline::page_span("PrePaint");
        let prepared = if execute_pending_updates {
            let (prepared, update) = self.ExecuteAllPendingUpdates(layout, lifecycle);
            result.composited_animation_update = update;
            prepared
        } else {
            Some(self.WalkPrePaintPhase(layout, lifecycle))
        };
        // Only children actually reached by the resident PrePaint walk become
        // clean. A display-locked frame owner must retain its dirty lifecycle.
        if let (Some(views), true) = (frames, prepared.is_some()) {
            for view in views {
                if self
                    .pre_paint
                    .LocalFramePrePaintCompleted(view.owner.paint.DisplayItemClientId())
                {
                    view.lifecycle.AdvanceTo(PaintLifecyclePhase::InPrePaint);
                    view.lifecycle.SetIntersectionObservationState(
                        self.pre_paint.IntersectionObservationState(),
                    );
                    view.lifecycle.AdvanceTo(PaintLifecyclePhase::PrePaintClean);
                }
            }
        }
        prepared
    }

    /// RunPaintLifecyclePhase up to the recording (local_frame_view.cc:2663,
    /// 3137-3219). PrePaint decides its own start from Paint's state: a
    /// pending scroll offset first tries the direct scroll-translation
    /// update; a retained PrePaint of this rendering update is continued; a
    /// held cycle (`holds_cycle`) with pending deferred updates executes
    /// them first; otherwise the walk runs. Returns false when nothing was
    /// recorded (a scroll-only frame updated directly, or directly updated
    /// composited values the embedder pushes first).
    #[allow(clippy::too_many_arguments)]
    fn RunPaintLifecyclePhase(
        &mut self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        frames: Option<&[LocalFrameViewPaintInput<'_>]>,
        editing: EditingPaintState,
        lifecycle: Option<&dyn PaintLifecycleObserver>,
        document: Option<canvas::CanvasDocumentIdentity>,
        retained: Option<PreparedPrePaint>,
        scroll_offset_changed: bool,
        compositor_scrollers: &[layout::values::PendingScrollUpdate],
        holds_cycle: bool,
        result: &mut PaintUpdateResult,
    ) -> bool {
        // An offset cc already applied: PrePaint's UpdateScrollTranslation
        // updates the ScrollTranslation in place and
        // DirectlyUpdateScrollOffsetTransform finds cc's value current
        // (paint_property_tree_builder.cc:3769-3828); a composited scroll
        // invalidates no paint, so nothing is recorded. A main-thread offset
        // pending in the same update takes the retained path below, which
        // also covers these scrollers.
        if !scroll_offset_changed && !compositor_scrollers.is_empty() {
            let update = self.DirectlyUpdateCompositorScrollOffsets(layout, compositor_scrollers);
            if update.is_ok() {
                result.scroll_update = Some(update);
                return false;
            }
        }
        let scroll_offset_changed = scroll_offset_changed || !compositor_scrollers.is_empty();
        if scroll_offset_changed {
            // A scroll offset marks paint properties dirty
            // (PaintLayerScrollableArea::UpdateScrollOffset,
            // paint_layer_scrollable_area.cc:427-481); PrePaint's
            // UpdateScrollTranslation plus
            // PaintArtifactCompositor::DirectlyUpdateScrollOffsetTransform
            // apply it (paint_property_tree_builder.cc:3769-3828). When the
            // retained update succeeds nothing else runs; otherwise the
            // ordinary walk follows.
            let update = self.DirectlyUpdateScrollOffset(layout);
            let updated = update.is_ok();
            result.scroll_update = Some(update);
            if updated {
                return false;
            }
        }
        // A separate PrePaint phase precedes the recording when it has its
        // own outputs (the pending updates) or child LocalFrameViews to
        // advance between the phases. Without a prepared walk, the recording
        // runs PrePaint itself.
        let prepared = if retained.is_some() {
            retained
        } else if holds_cycle && self.ShouldExecutePendingUpdates(frames) {
            self.pending_updates_executed = true;
            // No child view takes part (ShouldExecutePendingUpdates); the
            // phase publishes and advances none.
            let prepared = self.RunPrePaintLifecyclePhase(layout, None, lifecycle, true, result);
            if result.composited_animation_update.is_some() {
                // PaintArtifactCompositor::DirectlyUpdate* belongs to the
                // embedder: stop before recording and keep the walk (if one
                // ran) for the Update that continues this rendering update.
                self.retained_pre_paint = prepared;
                return false;
            }
            match (prepared, frames) {
                (Some(prepared), _) => Some(prepared),
                // Every pending update ran directly; no walk yet.
                (None, Some(_)) => {
                    self.RunPrePaintLifecyclePhase(layout, frames, lifecycle, false, result)
                }
                (None, None) => None,
            }
        } else {
            match frames {
                Some(_) => self.RunPrePaintLifecyclePhase(layout, frames, lifecycle, false, result),
                None => None,
            }
        };
        if let Some(views) = frames {
            // LocalFrameView::PaintTree (local_frame_view.cc:3157-3180).
            // PaintLayer's painting container chain ends at each LayoutView.
            // Visit children before their owners so nested frame changes reach
            // the local root before PaintLayerPainter can reuse a subsequence.
            for view in views.iter().rev() {
                if self
                    .pre_paint
                    .LocalFramePrePaintCompleted(view.owner.paint.DisplayItemClientId())
                {
                    view.lifecycle.AdvanceTo(PaintLifecyclePhase::InPaint);
                    if view.layout.PaintCursor().paint.PaintLayerSelfOrDescendantNeedsRepaint() {
                        view.owner.paint.SetPaintLayerDescendantNeedsRepaint();
                    }
                }
            }
        }
        self.PaintInternal(layout, editing, lifecycle, document, prepared);
        if let Some(views) = frames {
            for view in views {
                if self
                    .pre_paint
                    .LocalFramePrePaintCompleted(view.owner.paint.DisplayItemClientId())
                {
                    view.lifecycle.AdvanceTo(PaintLifecyclePhase::PaintClean);
                }
            }
        }
        true
    }

    /// PrePaintTreeWalk::WalkTree as its own lifecycle phase
    /// (local_frame_view.cc:2884-2937).
    fn WalkPrePaintPhase(
        &mut self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        lifecycle: Option<&dyn PaintLifecycleObserver>,
    ) -> PreparedPrePaint {
        if let Some(lifecycle) = lifecycle {
            lifecycle.AdvanceTo(PaintLifecyclePhase::InPrePaint);
        }
        WalkPrePaint(
            &mut self.pre_paint,
            PaintFragmentSource::FromCursor(layout.PaintCursor()),
            layout.PaintLease(),
        );
        self.pre_paint.CommitWalk();
        if let Some(lifecycle) = lifecycle {
            lifecycle
                .SetIntersectionObservationState(self.pre_paint.IntersectionObservationState());
            lifecycle.AdvanceTo(PaintLifecyclePhase::PrePaintClean);
        }
        PreparedPrePaint {
            source: layout.PaintLease(),
        }
    }

    /// Source: LocalFrameView::ExecuteAllPendingUpdates
    /// (local_frame_view.cc:5498-5525) at the start of
    /// PrePaintTreeWalk::WalkTree (pre_paint_tree_walk.cc:109) and
    /// PaintPropertyTreeBuilder::DirectlyUpdate{TransformMatrix,OpacityValue}
    /// (paint_property_tree_builder.cc:4844,4890). First execute the
    /// targeted pending transform/opacity update on the canonical retained
    /// ObjectPaintProperties slots. Any structural, owner, or
    /// compositing-reason change rejects that path and runs the ordinary
    /// complete PrePaint walk, leaving it prepared for Paint.
    fn ExecuteAllPendingUpdates(
        &mut self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        lifecycle: Option<&dyn PaintLifecycleObserver>,
    ) -> (
        Option<PreparedPrePaint>,
        Option<CompositedAnimationPropertyUpdate>,
    ) {
        if let Some(lifecycle) = lifecycle {
            lifecycle.AdvanceTo(PaintLifecyclePhase::InPrePaint);
        }
        if let Some(update) = self
            .pre_paint
            .DirectlyUpdateCompositedAnimationProperties(&self.animation_targeted_nodes)
        {
            if let Some(lifecycle) = lifecycle {
                lifecycle.AdvanceTo(PaintLifecyclePhase::PrePaintClean);
            }
            return (
                None,
                Some(CompositedAnimationPropertyUpdate {
                    transforms: update.transforms,
                    effects: update.effects,
                    bindings: update.bindings,
                }),
            );
        }
        WalkPrePaint(
            &mut self.pre_paint,
            PaintFragmentSource::FromCursor(layout.PaintCursor()),
            layout.PaintLease(),
        );
        let update = CollectCompositedAnimationPropertyUpdate(
            &self.pre_paint,
            layout.PaintCursor(),
            &self.animation_targeted_nodes,
        );
        self.pre_paint.CommitWalk();
        if let Some(lifecycle) = lifecycle {
            lifecycle
                .SetIntersectionObservationState(self.pre_paint.IntersectionObservationState());
            lifecycle.AdvanceTo(PaintLifecyclePhase::PrePaintClean);
        }
        (
            Some(PreparedPrePaint {
                source: layout.PaintLease(),
            }),
            update,
        )
    }

    /// The retained scroll-translation update of a scroll-only frame
    /// (paint_layer_scrollable_area.cc:427-481;
    /// paint_property_tree_builder.cc:3769-3828). Runs only for
    /// `PaintMutation::ScrollOffsetChanged`, whose sender proved the
    /// geometry retained. A rejection leaves the artifact unchanged.
    fn DirectlyUpdateScrollOffset(
        &mut self,
        layout_output: &layout::result::LayoutPaintOutput<'_>,
    ) -> Result<
        crate::scroll_paint_update::ScrollPropertyUpdate,
        crate::scroll_paint_update::ScrollPaintInvalidation,
    > {
        let mut trace = browser_tracing::span("paint", "PaintEngine.TryUpdateScrollProperties");
        trace.set("records_reused", 0.0);
        let Some(artifact) = self.persistent_data.GetPaintArtifactMut() else {
            return Err(crate::scroll_paint_update::ScrollPaintInvalidation::MissingCoverage);
        };
        trace.set("artifact_strong_count", Arc::strong_count(artifact) as f64);
        // Chromium scroll refresh versions the changed nodes and ancestor paths.
        // Keep the resident tree as the old geometry/context baseline: the
        // next ordinary Walk must compare it, not force unrelated subtrees.
        let result = crate::scroll_paint_update::TryUpdateScrollPropertiesWithPrePaint(
            PaintFragmentSource::FromCursor(layout_output.PaintCursor()),
            Arc::make_mut(artifact),
            &mut self.pre_paint,
            &mut self.retained_scroll_state,
            &mut self.retained_scroll_state_initialized,
            &self.painters,
        );
        trace.set("records_reused", result.is_ok() as u8 as f64);
        if result.is_ok() {
            let generation = self.pre_paint.property_node_store.CompositorUpdateGeneration();
            let cause = self.pre_paint.property_node_store.CompositorUpdateCause();
            if let Some(artifact) = self
                .persistent_data
                .GetPaintArtifactMut()
                .filter(|artifact| artifact.property_tree_update_generation != generation)
            {
                let artifact = Arc::make_mut(artifact);
                artifact.property_tree_update_generation = generation;
                artifact.property_tree_update_cause = cause;
            }
        }
        if let Ok(update) = &result {
            trace.set("updated_chunks", update.updated_chunks as f64);
            trace.set(
                "updated_scrollbar_records",
                update.updated_scrollbar_records as f64,
            );
        }
        result
    }

    /// The scroll-translation update of offsets cc already applied
    /// (`PaintMutation::CompositorScrollOffsetChanged`). Chromium's
    /// PaintLayerScrollableArea::UpdateScrollOffset marks the box for a paint
    /// property update for every scroll type (paint_layer_scrollable_area.cc:
    /// 447-449) and, for composited scrolling, invalidates no paint; PrePaint
    /// then rewrites the ScrollTranslation in place and
    /// DirectlyUpdateScrollOffsetTransform keeps PaintArtifactCompositor off
    /// the full update (paint_property_tree_builder.cc:3769-3828). Each
    /// scroller's ScrollTranslation is reached in O(1) through its own box
    /// (PaintLayerScrollableArea::FromNode); no fragment is walked, no
    /// retained coverage is captured and nothing is recorded. A rejection
    /// changes nothing.
    fn DirectlyUpdateCompositorScrollOffsets(
        &mut self,
        layout_output: &layout::result::LayoutPaintOutput<'_>,
        scrollers: &[layout::values::PendingScrollUpdate],
    ) -> Result<
        crate::scroll_paint_update::ScrollPropertyUpdate,
        crate::scroll_paint_update::ScrollPaintInvalidation,
    > {
        let mut trace = browser_tracing::span("paint", "PaintEngine.DirectlyUpdateCompositorScrollOffsets");
        trace.set("scrollers", scrollers.len() as f64);
        if self.persistent_data.GetPaintArtifact().is_none() {
            trace.set("updated", 0.0);
            return Err(crate::scroll_paint_update::ScrollPaintInvalidation::MissingCoverage);
        }
        let result = crate::scroll_paint_update::DirectlyUpdateCompositorScrollTranslations(
            layout_output,
            scrollers,
            &mut self.pre_paint,
        );
        trace.set("updated", result.is_ok() as u8 as f64);
        trace.set("records_reused", result.is_ok() as u8 as f64);
        if result.is_ok() {
            let generation = self.pre_paint.property_node_store.CompositorUpdateGeneration();
            let cause = self.pre_paint.property_node_store.CompositorUpdateCause();
            if let Some(artifact) = self
                .persistent_data
                .GetPaintArtifactMut()
                .filter(|artifact| artifact.property_tree_update_generation != generation)
            {
                let artifact = Arc::make_mut(artifact);
                artifact.property_tree_update_generation = generation;
                artifact.property_tree_update_cause = cause;
            }
        }
        result
    }

    /// End of the PaintController cycle: complete client validation and
    /// publish an immutable output (PaintController::~PaintController /
    /// CommitNewDisplayItems, paint_controller.cc:127-143;
    /// LocalFrameView::PaintTree, local_frame_view.cc:3220-3241). The clients
    /// on the LayoutObjects of every painted LocalFrameView are validated
    /// through the borrowed root fragments; Page never receives mutable
    /// access to the artifact or the client set.
    fn CommitPaint(
        &mut self,
        layout: &layout::result::LayoutPaintOutput<'_>,
        frames: Option<&[LocalFrameViewPaintInput<'_>]>,
    ) -> PaintOutput {
        let mut trace = browser_tracing::span("paint_commit", "PaintCommit.Publish");
        self.recorded_since_commit = false;
        self.pending_updates_executed = false;
        let repainted = std::mem::take(&mut self.repainted_since_commit);
        let generation = self.pre_paint.property_node_store.CompositorUpdateGeneration();
        let cause = self.pre_paint.property_node_store.CompositorUpdateCause();
        let current = self
            .persistent_data
            .GetPaintArtifactMut()
            .expect("Paint must complete before commit");
        // Source: paint_controller.cc:127-143. Only the PaintController cycle
        // that produced a new artifact validates its clients and clears its
        // chunks' client_is_just_created; that artifact has not been handed
        // to Page or Layerize yet, so the write is in place. A frame that
        // kept the current artifact (LocalFrameView::PaintTree without
        // repaint, local_frame_view.cc:3185-3227) has no clients to validate
        // and leaves the shared artifact untouched.
        let clients = if repainted {
            let artifact = Arc::make_mut(current);
            let clients = crate::PaintController::ValidateForCommittedPaint(artifact);
            artifact.property_tree_update_generation = generation;
            artifact.property_tree_update_cause = cause;
            clients
        } else {
            // LocalFrameView::SetPaintArtifactCompositorNeedsUpdate's typed
            // value (local_frame_view.cc:3545-3563). It versions the shared
            // artifact only when PrePaint actually changed property nodes
            // beyond composited values; the copy is the shallow artifact
            // header, every recording Arc stays shared.
            if current.property_tree_update_generation != generation {
                let current = Arc::make_mut(current);
                current.property_tree_update_generation = generation;
                current.property_tree_update_cause = cause;
            }
            std::collections::HashSet::new()
        };
        let recording_revision = current.recording_revision;
        self.performance.commit = crate::paint_commit::PaintCommitMetrics {
            clients: clients.len(),
            recording_revision,
        };
        trace.set("clients", clients.len() as f64);
        trace.set("repainted", repainted as u8 as f64);
        trace.set("recording_revision", recording_revision as f64);
        // ~PaintController validates the used clients through their own
        // pointers (paint_controller.cc:127-143), never by walking the
        // LayoutObject tree. PrePaint's committed-client directory, kept by
        // the walk for the occurrences it visits, resolves each id to its
        // live client in O(used clients); only the ids it cannot resolve
        // (the caret clients, a payload without a live client) are validated
        // on their source owners, in every painted frame's LayoutObject tree,
        // which LocalFrameView::PaintTree then clears of repaint flags.
        let unresolved = self.pre_paint.ValidateLiveClientsForCommittedPaint(&clients);
        trace.set("unresolved_clients", unresolved.len() as f64);
        self.pre_paint.CommitClients(clients.iter().copied());
        layout.CommitPaintClients(&unresolved);
        for view in frames.unwrap_or_default() {
            view.layout.CommitPaintClients(&unresolved);
        }
        PaintOutput::new(
            self.persistent_data
                .GetPaintArtifact()
                .expect("committed Paint result")
                .clone(),
        )
    }
}

impl PaintEngine {
    /// The one door for every outside input to Paint. Runs synchronously,
    /// changes only Paint's own state through its private setters and
    /// reports which lifecycle phases became dirty:
    /// - `paint_resources`: the change was applied in place to the current
    ///   artifact (resource catalog or one image revision); the artifact
    ///   must reach Layerize, no repaint is needed.
    /// - `paint`: PrePaint/Paint must run (no artifact yet, a rejected
    ///   in-place resource change, a viewport, cc layer, wheel-target or
    ///   deferred property change).
    /// - `NONE`: nothing changed.
    ///
    /// Resource changes go to the artifact this engine's persistent
    /// PaintController data owns. Chromium's PaintControllerPersistentData
    /// is the only document-side owner of the current PaintArtifact
    /// (paint_controller.h:85-99); LocalFrameView reads it there
    /// (local_frame_view.cc:4399-4406) and the embedder never holds its own
    /// reference. The update is in place; Arc copy-on-write happens only
    /// while Layerize still retains the previous artifact (the
    /// PaintArtifactCompositor's retained reference).
    pub fn Apply(
        &mut self,
        mutation: crate::mutation::PaintMutation,
    ) -> foundation::LifecycleInvalidation {
        use crate::mutation::PaintMutation;
        use foundation::LifecycleInvalidation;
        match mutation {
            PaintMutation::ImageChanged {
                image_id,
                revision,
                frame,
            } => {
                let before = self
                    .persistent_data
                    .GetPaintArtifact()
                    .and_then(|artifact| artifact.resources.as_ref())
                    .map(Arc::as_ptr);
                if self
                    .ApplyResourceMutation(ResourceMutation::ImageChanged {
                        image_id,
                        revision,
                        frame,
                    })
                    .is_none()
                {
                    // No artifact yet, or the in-place change was rejected
                    // (size or content-kind change): only a repaint can
                    // record the new image.
                    return LifecycleInvalidation::PAINT;
                }
                let after = self
                    .persistent_data
                    .GetPaintArtifact()
                    .and_then(|artifact| artifact.resources.as_ref())
                    .map(Arc::as_ptr);
                if before == after {
                    // The committed revision already subsumes this change.
                    LifecycleInvalidation::NONE
                } else {
                    LifecycleInvalidation::PAINT_RESOURCES
                }
            }
            PaintMutation::SetBaseBackgroundColor {
                color,
                paints_opaque,
                clear,
            } => {
                let base = Some(BaseBackground {
                    color,
                    paints_opaque,
                    clear,
                });
                if self.frame_resources.base_background == base {
                    return LifecycleInvalidation::NONE;
                }
                self.frame_resources.base_background = base;
                self.frame_resources.merged = None;
                // The committed artifact's catalog takes the new facts in
                // place (copy-on-write while Layerize retains it); the next
                // recording publishes them with Layout's catalog.
                let Some(artifact) = self.persistent_data.GetPaintArtifactMut() else {
                    return LifecycleInvalidation::PAINT;
                };
                let current = artifact.resources.clone();
                match self.frame_resources.Apply(current.clone()) {
                    Some(resources)
                        if !current
                            .as_ref()
                            .is_some_and(|current| Arc::ptr_eq(current, &resources)) =>
                    {
                        Arc::make_mut(artifact).ReplaceResources(resources);
                        LifecycleInvalidation::PAINT_RESOURCES
                    }
                    _ => LifecycleInvalidation::NONE,
                }
            }
            PaintMutation::ScheduleDeferredPropertyUpdates { node_ids } => {
                if node_ids.is_empty() && self.animation_targeted_nodes.is_empty() {
                    return LifecycleInvalidation::NONE;
                }
                self.animation_targeted_nodes = node_ids;
                self.pending_updates_executed = false;
                // AddPending{Transform,Opacity}Update only schedules a frame
                // (local_frame_view.cc:5461-5487); the pending set is executed
                // in place by PrePaint (pre_paint_tree_walk.cc:109), so the
                // direct-update path stays admissible: no repaint.
                LifecycleInvalidation::VISUAL_UPDATE
            }
            PaintMutation::CancelDeferredPropertyUpdates => {
                self.animation_targeted_nodes.clear();
                self.pending_updates_executed = false;
                // The rendering update the set belonged to is over (or a
                // full PrePaint supersedes it); nothing continues its walk.
                self.retained_pre_paint = None;
                LifecycleInvalidation::NONE
            }
            PaintMutation::SetTapHighlight(target) => {
                self.link_highlight = target.map(crate::link_highlight_impl::LinkHighlightImpl::new);
                self.link_highlight_changed = true;
                self.pre_paint.property_node_store.SetPaintArtifactCompositorNeedsUpdate("link_highlight");
                LifecycleInvalidation::PAINT
            }
            PaintMutation::SetCaretVisibleIfActive { visible } => {
                // FrameCaret::SetVisibleIfActive: effect_->Update with the
                // new opacity, in place; the caller updates the composited
                // value directly or falls back to a repaint.
                self.caret_effect.SetVisibleIfActive(visible);
                LifecycleInvalidation::NONE
            }
            PaintMutation::SetPaintArtifactCompositorNeedsUpdate => {
                // PaintArtifactCompositor::SetNeedsUpdate only: the caller
                // schedules its own repaint.
                self.pre_paint
                    .property_node_store
                    .SetPaintArtifactCompositorNeedsUpdate("frame_view");
                LifecycleInvalidation::NONE
            }            PaintMutation::ScrollOffsetChanged => {
                // PaintLayerScrollableArea::UpdateScrollOffset marks the
                // scroll translation for update; the next Update applies it
                // directly before any walk.
                self.scroll_offset_changed = true;
                LifecycleInvalidation::PAINT
            }
            PaintMutation::CompositorScrollOffsetChanged { scrollers } => {
                // The same SetNeedsPaintPropertyUpdate for an offset cc
                // already applied; the next Update updates the translations
                // directly.
                // Document already coalesced each batch by node. Move its
                // allocation across the boundary. Only a second batch before
                // Paint needs merging, keeping the first origin for each node.
                if self.compositor_scrollers.is_empty() {
                    self.compositor_scrollers = scrollers;
                } else {
                    for update in scrollers {
                        if !self.compositor_scrollers.iter().any(|s| s.node_id == update.node_id) {
                            self.compositor_scrollers.push(update);
                        }
                    }
                }
                LifecycleInvalidation::PAINT
            }
            PaintMutation::VisualViewportChanged(state) => {
                if self.pre_paint.SetVisualViewportState(state) {
                    LifecycleInvalidation::PAINT
                } else {
                    LifecycleInvalidation::NONE
                }
            }
            PaintMutation::SetCcLayer { node_id, layer } => {
                // HTMLMediaElement::SetCcLayer (html_media_element.cc:4791-4797)
                // only marks a compositing update when the layer changes; a new
                // frame on the same layer reaches the compositor through its
                // surface, not through paint.
                if self.SetForeignLayer(node_id, layer) {
                    LifecycleInvalidation::VISUAL_UPDATE
                } else {
                    LifecycleInvalidation::NONE
                }
            }
            PaintMutation::BlockingWheelEventHandlersChanged(targets) => {
                if self.pre_paint.SetBlockingWheelEventHandlerTargets(targets) {
                    LifecycleInvalidation::PAINT
                } else {
                    LifecycleInvalidation::NONE
                }
            }
        }
    }

    fn ApplyResourceMutation(
        &mut self,
        mutation: ResourceMutation,
    ) -> Option<crate::paint_commit::ResourceMutationResult> {
        let artifact = self.persistent_data.GetPaintArtifactMut()?;
        let artifact = Arc::make_mut(artifact);
        artifact.ApplyResourceMutation(mutation)
    }

    /// Publish the resident compositor layer used by VideoPainter's normal
    /// foreground path. Passing `None` detaches the node without affecting
    /// unrelated paint resources or the package graph.
    /// Returns whether the node's layer identity changed.
    fn SetForeignLayer(&mut self, node_id: u64, layer: Option<Arc<dyn ForeignLayer>>) -> bool {
        let changed = if let Some(layer) = layer {
            let previous = self.foreign_layers.insert(node_id, layer.clone());
            !previous.is_some_and(|previous| Arc::ptr_eq(&previous, &layer))
        } else {
            self.foreign_layers.remove(&node_id).is_some()
        };
        if changed {
            self.changed_foreign_layers.push(node_id);
        }
        changed
    }

    /// Publish actual EmbeddedContentView owners for the next cross-document
    /// walk. This never records a child artifact or changes child lifecycle.
    fn SetLocalFrameViews(&mut self, views: &[LocalFrameViewPaintInput<'_>]) {
        self.pre_paint.SetLocalFrameViews(views.iter().map(|view| {
            prepaint::pre_paint_tree_walk::EmbeddedLocalFrameView::new(
                view.owner,
                view.layout,
                view.is_cross_origin_to_parent,
            )
            .WithBlockingWheelEventHandlerTargets(view.blocking_wheel_targets.clone())
        }));
    }
}
