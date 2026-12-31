//! Ports of Blink's PaintArtifactCompositorTest
//! (third_party/blink/renderer/platform/graphics/compositing/
//! paint_artifact_compositor_test.cc:77-5504, Chromium
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) over the concrete engine: the
//! main LayerTreeHost and PaintArtifactCompositor a `LayerizeEngine` owns,
//! fed with real PaintArtifacts and Paint property nodes.
//!
//! Like the Blink fixture (paint_artifact_compositor_test.cc:83-158), each
//! test attaches PAC's root layer to the host, then calls
//! PaintArtifactCompositor::Update directly with default ViewportProperties
//! and no scroll translation nodes, and reads the root layer's children.
use super::assembly::*;
use crate::{
    cc::layers::layer::{Layer, LayerContext, LayerRef},
    commit::{
        geometry::{Size, Vector2dF},
        main_callbacks::ResultTaskRunner,
        main_effects::MainHostInit,
        property_tree_services::PropertyTreesOwnerId,
    },
    runtime::{
        main_host_params::CreateMainHostParams, paint::ForeignLayerRef, proxy_main::ProxyMainState,
    },
    testing::{
        color, create_clip, create_opacity_effect, create_scroll_translation_state,
        create_translation, rect, root, TestPaintArtifact,
    },
    third_party::blink::renderer::platform::graphics::compositing::{
        paint_artifact_compositor::{
            PaintArtifactCompositor, PaintArtifactCompositorContext, UpdateType, ViewportProperties,
        },
        pending_layer::LcdTextPreference,
    },
};
use compositor_values::compositor_config::CompositorConfig;
use foundation::{CompositingReason, PaintColor};
use paint_artifact::paint_property_tree::{PaintPropertyChangeType, PropertyTreeState};
use std::sync::Arc;

/// The main task runner of a fixture that never runs main tasks
/// (base::TestSimpleTaskRunner, never drained).
struct NoMainTasks;
impl ResultTaskRunner for NoMainTasks {
    fn PostTask(&self, _task: Box<dyn FnOnce() + Send>) {}
}

/// paint_artifact_compositor_test.cc:77-247 PaintArtifactCompositorTest.
struct Fixture {
    host: Box<dyn IMainLayerTreeHost>,
    paint: Arc<MainPaintServices>,
    pac: Option<PaintArtifactCompositor>,
    _callbacks: Arc<PacScrollCallbacks>,
}

impl Fixture {
    fn new() -> Self {
        let params = CreateMainHostParams(&CompositorConfig::default()).expect("main host params");
        let endpoint = ProxyMainState::new(
            Default::default(),
            Arc::new(NoMainTasks),
            params.commit_request_trace,
        );
        let paint = MainPaintEngine::default()
            .CreatePaintServices(MainPaintInit {
                features: params.paint_features,
                diagnostics: params.paint_diagnostics,
                allocator: Default::default(),
            })
            .expect("CPU paint services");
        let mut host = MainLayerTreeHostEngine.CreateLayerTreeHost(MainLayerTreeHostInit {
            paint: paint.CcServices().clone(),
            params: MainHostInit {
                id: params.id,
                owner: PropertyTreesOwnerId::FromOwnerValue(params.id),
                mutator: params.animation_host,
                settings: params.settings,
                threaded: false,
                background_color: None,
                impl_on_owner_sequence: true,
                sink: endpoint,
            },
        });
        // The Blink fixture exercises concrete PAC methods directly. Borrow
        // the same layer context as the production engine without downcasts.
        let callbacks = PacScrollCallbacks::new(Default::default());
        let mut pac = paint.CreateCompositor(Arc::downgrade(&callbacks), &mut host.Layers());
        pac.SetLCDTextPreference(LcdTextPreference::kStronglyPreferred);
        host.SetRootLayer(pac.RootLayer().cloned());
        Self {
            host,
            paint,
            pac: Some(pac),
            _callbacks: callbacks,
        }
    }

    fn pac(&mut self) -> &mut PaintArtifactCompositor {
        self.pac.as_mut().expect("PAC")
    }

    /// paint_artifact_compositor_test.cc:142-151 Update: SetNeedsUpdate,
    /// then PaintArtifactCompositor::Update.
    fn update(&mut self, artifact: &Arc<PaintArtifact>) {
        let Self {
            host, paint, pac, ..
        } = self;
        let pac = pac.as_mut().expect("PAC");
        let mut layer = host.Layers();
        pac.SetNeedsUpdate();
        let mut context = PaintArtifactCompositorContext {
            layer: &mut layer,
            services: &**paint,
        };
        pac.Update(
            artifact.clone(),
            &ViewportProperties::default(),
            Vec::new(),
            Vec::new(),
            &mut context,
        );
    }

    /// PaintArtifactCompositor::TryFastPathUpdate with the live context.
    fn try_fast_path_update(&mut self, artifact: &Arc<PaintArtifact>) -> bool {
        let Self {
            host, paint, pac, ..
        } = self;
        let pac = pac.as_mut().expect("PAC");
        let mut layer = host.Layers();
        let mut context = PaintArtifactCompositorContext {
            layer: &mut layer,
            services: &**paint,
        };
        pac.TryFastPathUpdate(artifact.clone(), &mut context)
    }

    /// PaintArtifactCompositor::SetNeedsUpdateAfterRepaint
    /// (paint_artifact_compositor.cc:646-668).
    fn set_needs_update_after_repaint(
        &mut self,
        previous: &PaintArtifact,
        repainted: &PaintArtifact,
    ) {
        let Self { paint, pac, .. } = self;
        pac.as_mut()
            .expect("PAC")
            .SetNeedsUpdateAfterRepaint(previous, repainted, &**paint);
    }

    /// A live LayerContext over the main host, for creating layers.
    fn with_context<R>(&mut self, f: impl FnOnce(&mut LayerContext<'_>) -> R) -> R {
        let Self { host, .. } = self;
        let mut c = host.Layers();
        f(&mut c)
    }

    /// RootLayer()->children() (paint_artifact_compositor_test.cc:186-190)
    /// with the context to read them.
    fn with_layers<R>(&mut self, f: impl FnOnce(&[LayerRef], &LayerContext<'_>) -> R) -> R {
        let Self { host, pac, .. } = self;
        let c = host.Layers();
        let root_layer = pac
            .as_ref()
            .expect("PAC")
            .RootLayer()
            .expect("PAC root layer")
            .clone();
        let layers: Vec<LayerRef> = root_layer.children(&c).iter().cloned().collect();
        f(&layers, &c)
    }

    fn check_recording(&mut self, width: i32, height: i32) {
        let layer = self.with_layers(|layers, _| layers[0].clone());
        let picture = layer.GetPicture(&mut self.host.Layers()).expect("drawable layer");
        assert_eq!(picture.bounds.width(), width);
        assert_eq!(picture.bounds.height(), height);
        let record = picture.record.buffer().expect("painted content");
        assert!(Arc::ptr_eq(record.values(), &self.paint.PaintValues()));
    }

    fn layer_count(&mut self) -> usize {
        self.with_layers(|layers, _| layers.len())
    }
}

impl Drop for Fixture {
    // paint_artifact_compositor_test.cc:100-105 TearDown: the PAC releases
    // its layers with the live context and the root is detached.
    fn drop(&mut self) {
        self.host.WaitForCommitRelease();
        self.pac.take().unwrap().Destroy(&mut self.host.Layers());
        self.host.SetRootLayer(None);
    }
}

fn white() -> PaintColor {
    color(1., 1., 1.)
}
fn gray() -> PaintColor {
    color(0.5, 0.5, 0.5)
}
fn black() -> PaintColor {
    color(0., 0., 0.)
}

fn with_transform(transform: &Arc<paint_artifact::paint_property_tree::TransformPaintPropertyNode>) -> PropertyTreeState {
    let mut state = root();
    state.transform = transform.clone();
    state
}

fn with_effect(effect: &Arc<paint_artifact::paint_property_tree::EffectPaintPropertyNode>) -> PropertyTreeState {
    let mut state = root();
    state.effect = effect.clone();
    state
}

// Source: paint_artifact_compositor_test.cc:253-256 (EmptyPaintArtifact).
#[test]
fn empty_paint_artifact() {
    let mut f = Fixture::new();
    f.update(&Arc::new(PaintArtifact::default()));
    assert_eq!(f.layer_count(), 0);
}

// Source: paint_artifact_compositor_test.cc:258-271 (OneChunkWithAnOffset).
#[test]
fn one_chunk_with_an_offset() {
    let mut f = Fixture::new();
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .rect_drawing(rect(50., -50., 100., 100.), white())
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 1);
        assert_eq!(*layers[0].bounds(c), Size::new(100, 100));
        assert_eq!(layers[0].offset_to_transform_parent(c), Vector2dF::new(50., -50.));
        assert!(layers[0].draws_content(c));
    });
    f.check_recording(100, 100);
}

// Source: paint_artifact_compositor_test.cc:343-382 (OneTransform). Blink
// uses a rotation; here the composited transform is a 2D translation with
// will-change: transform, because a 2D translation whose only reason is
// k3DTransform is decomposited (pending_layer.cc:541-625 DecompositeTransforms). The
// two chunks under it share one layer and the chunk between them, which does
// not overlap the second, gets its own layer.
#[test]
fn one_transform() {
    let mut f = Fixture::new();
    let transform = create_translation(
        &root().transform,
        100.,
        0.,
        &[CompositingReason::kWillChangeTransform],
    );
    let artifact = TestPaintArtifact::new()
        .chunk(&with_transform(&transform))
        .rect_drawing(rect(0., 0., 100., 100.), white())
        .chunk(&root())
        .rect_drawing(rect(0., 0., 100., 100.), gray())
        .chunk(&with_transform(&transform))
        .rect_drawing(rect(100., 0., 100., 100.), black())
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 2);
        assert_eq!(*layers[0].bounds(c), Size::new(200, 100));
        assert_eq!(*layers[1].bounds(c), Size::new(100, 100));
        assert_ne!(layers[0].transform_tree_index(c), layers[1].transform_tree_index(c));
    });
}

// Source: paint_artifact_compositor_test.cc:1004-1022 (ForeignLayerPassesThrough).
#[test]
fn foreign_layer_passes_through() {
    let mut f = Fixture::new();
    let layer = f.with_context(|c| {
        let layer = Layer::Create(c.Services());
        layer.SetIsDrawable(true, c);
        layer.SetBounds(Size::new(400, 300), c);
        layer
    });
    let foreign = f.with_context(|c| {
        Arc::new(ForeignLayerRef::new(layer.clone(), c)) as Arc<dyn paint_artifact::ForeignLayer>
    });
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .rect_drawing(rect(0., 0., 100., 100.), white())
        .foreign_layer_chunk(foreign, 50., 60.)
        .chunk(&root())
        .rect_drawing(rect(0., 0., 100., 100.), gray())
        .build();
    assert_eq!(artifact.chunks.get(&::paint::artifact::artifact_access()).len(), 3);
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 3);
        assert!(layers[1] == layer);
        assert_eq!(*layers[1].bounds(c), Size::new(400, 300));
        assert_eq!(layers[1].offset_to_transform_parent(c), Vector2dF::new(50., 60.));
    });
}

// Source: paint_artifact_compositor_test.cc:1082-1091 (ScrollState1) and
// 1117-1176 (OneScrollNodeComposited): a composited scroll translation
// creates a cc scroll node (#2; #0 is null and #1 the root), shared by the
// scroll hit test layer and the scrolling contents layer.
#[test]
fn one_scroll_node_composited() {
    let mut f = Fixture::new();
    let container = rect(3., 5., 11., 13.);
    let scroll_state = create_scroll_translation_state(
        &root(),
        7.,
        9.,
        container,
        27.,
        31.,
        &[CompositingReason::kOverflowScrolling],
    );
    let artifact = TestPaintArtifact::new()
        .scroll_hit_test_chunk(&root(), &scroll_state.transform, container)
        .chunk(&scroll_state)
        .rect_drawing(rect(-110., 12., 170., 19.), white())
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 2);
        let (scroll_layer, contents) = (&layers[0], &layers[1]);
        assert_eq!(scroll_layer.scroll_tree_index(c), 2);
        assert_eq!(contents.scroll_tree_index(c), 2);
        // The scroll layer is sized to the container bounds.
        assert_eq!(*scroll_layer.bounds(c), Size::new(11, 13));
        assert_eq!(scroll_layer.offset_to_transform_parent(c), Vector2dF::new(3., 5.));
        // The scrolling contents layer is clipped to the scrolling range.
        assert_eq!(*contents.bounds(c), Size::new(27, 19));
        assert_eq!(contents.offset_to_transform_parent(c), Vector2dF::new(3., 12.));
    });
}

// Source: paint_artifact_compositor_test.cc:1774-1795 (MergeSimpleChunks).
#[test]
fn merge_simple_chunks() {
    let mut f = Fixture::new();
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .rect_drawing(rect(0., 0., 100., 100.), white())
        .chunk(&root())
        .rect_drawing(rect(0., 0., 200., 300.), gray())
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 1);
        assert_eq!(*layers[0].bounds(c), Size::new(200, 300));
    });
}

// Source: paint_artifact_compositor_test.cc:1827-1856 (Merge2DTransform): a
// 2D translation without compositing reasons is decomposited into the layer.
#[test]
fn merge_2d_transform() {
    let mut f = Fixture::new();
    let transform = create_translation(&root().transform, 50., 50., &[]);
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .rect_drawing(rect(0., 0., 100., 100.), white())
        .chunk(&with_transform(&transform))
        .rect_drawing(rect(0., 0., 100., 100.), black())
        .chunk(&root())
        .rect_drawing(rect(0., 0., 200., 300.), gray())
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 1);
        assert_eq!(*layers[0].bounds(c), Size::new(200, 300));
    });
}

// Source: paint_artifact_compositor_test.cc:1920-1949 (MergeOpacity): an
// opacity effect without compositing reasons is decomposited.
#[test]
fn merge_opacity() {
    let mut f = Fixture::new();
    let effect = create_opacity_effect(&root().effect, 2. / 255., &[]);
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .rect_drawing(rect(0., 0., 100., 100.), white())
        .chunk(&with_effect(&effect))
        .rect_drawing(rect(0., 0., 100., 100.), black())
        .chunk(&root())
        .rect_drawing(rect(0., 0., 200., 300.), gray())
        .build();
    f.update(&artifact);
    assert_eq!(f.layer_count(), 1);
}

// Source: paint_artifact_compositor_test.cc:2691-2733
// (UpdateProducesNewSequenceNumber).
#[test]
fn update_produces_new_sequence_number() {
    let mut f = Fixture::new();
    let transform = create_translation(
        &root().transform,
        100.,
        0.,
        &[CompositingReason::k3DTransform],
    );
    let clip = create_clip(&root().clip, &root().transform, rect(100., 100., 300., 200.), 0.);
    let effect = create_opacity_effect(&root().effect, 0.5, &[]);
    let artifact = TestPaintArtifact::new()
        .chunk(&PropertyTreeState {
            transform,
            clip,
            effect,
        })
        .rect_drawing(rect(0., 0., 100., 100.), white())
        .chunk(&root())
        .rect_drawing(rect(0., 0., 100., 100.), gray())
        .build();
    let sequence_numbers = |f: &mut Fixture| {
        f.with_layers(|layers, c| {
            layers
                .iter()
                .map(|layer| layer.property_tree_sequence_number(c))
                .collect::<Vec<_>>()
        })
    };
    f.update(&artifact);
    let first = sequence_numbers(&mut f);
    assert_eq!(first.len(), 2);
    assert!(first[0] > 0);
    assert_eq!(first[0], first[1]);
    for update in 1..=2 {
        f.update(&artifact);
        assert_eq!(sequence_numbers(&mut f), vec![first[0] + update; 2]);
    }
}

// Source: paint_artifact_compositor_test.cc:2752-2771 (DecompositeEffect).
#[test]
fn decomposite_effect() {
    let mut f = Fixture::new();
    let effect = create_opacity_effect(&root().effect, 0.5, &[]);
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .rect_drawing(rect(50., 25., 100., 100.), gray())
        .chunk(&with_effect(&effect))
        .rect_drawing(rect(25., 75., 100., 100.), gray())
        .chunk(&root())
        .rect_drawing(rect(75., 75., 100., 100.), gray())
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].offset_to_transform_parent(c), Vector2dF::new(25., 25.));
        assert_eq!(*layers[0].bounds(c), Size::new(150, 150));
    });
}

// Source: paint_artifact_compositor_test.cc:2773-2802
// (DirectlyCompositedEffect): an effect with a direct compositing reason is
// composited, so its chunk gets its own layer and cc effect node.
#[test]
fn directly_composited_effect() {
    let mut f = Fixture::new();
    let effect = create_opacity_effect(
        &root().effect,
        0.5,
        &[CompositingReason::kWillChangeOpacity],
    );
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .rect_drawing(rect(50., 25., 100., 100.), gray())
        .chunk(&with_effect(&effect))
        .rect_drawing(rect(25., 75., 100., 100.), gray())
        .chunk(&root())
        .rect_drawing(rect(75., 75., 100., 100.), gray())
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 3);
        let offsets = [(50., 25.), (25., 75.), (75., 75.)];
        for (layer, (x, y)) in layers.iter().zip(offsets) {
            assert_eq!(layer.offset_to_transform_parent(c), Vector2dF::new(x, y));
            assert_eq!(*layer.bounds(c), Size::new(100, 100));
        }
        assert_eq!(layers[0].effect_tree_index(c), layers[2].effect_tree_index(c));
        assert_ne!(layers[1].effect_tree_index(c), layers[0].effect_tree_index(c));
    });
}

// Source: paint_artifact_compositor_test.cc:216-227
// (UpdateWithEffectivelyInvisibleChunk) and 2928-2934
// (EffectivelyInvisibleChunk).
#[test]
fn effectively_invisible_chunk() {
    let mut f = Fixture::new();
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .effectively_invisible()
        .rect_drawing(rect(10., 0., 10., 10.), color(1., 0., 0.))
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 1);
        assert_eq!(*layers[0].bounds(c), Size::new(10, 10));
        assert!(!layers[0].draws_content(c));
    });
}

// Source: paint_artifact_compositor_test.cc:4067-4080 (SolidColor).
#[test]
fn solid_color() {
    let mut f = Fixture::new();
    let artifact = TestPaintArtifact::new()
        .chunk(&root())
        .rect_drawing(rect(100., 200., 300., 400.), black())
        .is_solid_color()
        .build();
    f.update(&artifact);
    f.with_layers(|layers, c| {
        assert_eq!(layers.len(), 1);
        let layer = &layers[0];
        assert_eq!(layer.offset_to_transform_parent(c), Vector2dF::new(100., 200.));
        assert_eq!(*layer.bounds(c), Size::new(300, 400));
        assert!(layer.draws_content(c));
        assert!(layer.IsSolidColorLayerForTesting());
        let background = layer.background_color(c);
        assert_eq!(
            (background.red, background.green, background.blue, background.alpha),
            (0., 0., 0., 1.)
        );
    });
    f.check_recording(300, 400);
}

// Source: paint_artifact_compositor_test.cc:5342-5367
// (ClearChangedStateWithIndirectTransform): the full update clears the
// change markers of the chunk's nodes and of the transforms its clips are
// in, so the following fast-path update has nothing to do.
#[test]
fn clear_changed_state_with_indirect_transform() {
    let mut f = Fixture::new();
    let root_state = root();
    // t1 and t2 are siblings; c1 and c2 are parent and child, referencing t1
    // and t2.
    let t1 = create_translation(&root_state.transform, 1., 1., &[]);
    let t2 = create_translation(&root_state.transform, 2., 2., &[]);
    let c1 = create_clip(&root_state.clip, &t1, rect(1., 1., 1., 1.), 0.);
    let c2 = create_clip(&c1, &t2, rect(2., 2., 2., 2.), 0.);
    let changes = || {
        paint_artifact::property_cell::with_access(|access| {
            [
                t1.lifecycle.node_changed(access),
                t2.lifecycle.node_changed(access),
                c1.lifecycle.node_changed(access),
                c2.lifecycle.node_changed(access),
            ]
        })
    };
    assert_eq!(changes(), [PaintPropertyChangeType::NodeAddedOrRemoved; 4]);
    let artifact = TestPaintArtifact::new()
        .chunk(&PropertyTreeState {
            transform: t2.clone(),
            clip: c2.clone(),
            effect: root_state.effect.clone(),
        })
        .rect_drawing(rect(2., 2., 2., 2.), black())
        .build();
    f.update(&artifact);
    assert_eq!(changes(), [PaintPropertyChangeType::Unchanged; 4]);
    assert!(f.try_fast_path_update(&artifact));
}

// Source: paint_artifact_compositor.cc:520-616,646-668
// (NeedsFullUpdateAfterPaintingChunk, SetNeedsUpdateAfterRepaint) and the
// TryFastPathUpdate pattern of paint_artifact_compositor_test.cc:5327-5340
// (RepaintIndirectScrollHitTest): a repaint that keeps every chunk's
// identity, bounds and properties takes the repaint fast path; a changed
// chunk bound needs the full update.
#[test]
fn repaint_takes_the_fast_path_unless_bounds_change() {
    let mut f = Fixture::new();
    let frame = |width: f64, fill: PaintColor| {
        TestPaintArtifact::new()
            .chunk_with_id(100, paint_artifact::display_item_id::DisplayItemIdType::kLayerChunk, &root())
            .rect_drawing(rect(0., 0., width, 100.), fill)
            .build()
    };
    let first = frame(100., white());
    f.update(&first);
    assert_eq!(f.pac().NeedsUpdate(), UpdateType::kNone);

    let repainted = frame(100., black());
    f.set_needs_update_after_repaint(&first, &repainted);
    assert_eq!(f.pac().NeedsUpdate(), UpdateType::kRepaint);
    assert!(f.try_fast_path_update(&repainted));
    assert_eq!(f.pac().PreviousUpdateForTesting(), UpdateType::kRepaint);
    assert_eq!(f.pac().NeedsUpdate(), UpdateType::kNone);
    assert_eq!(f.layer_count(), 1);

    let resized = frame(200., black());
    f.set_needs_update_after_repaint(&repainted, &resized);
    assert_eq!(f.pac().NeedsUpdate(), UpdateType::kFull);
    assert!(!f.try_fast_path_update(&resized));
    f.update(&resized);
    assert_eq!(f.pac().PreviousUpdateForTesting(), UpdateType::kFull);
}
