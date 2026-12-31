//! Exercise the public constructor and ProxyMain's actual commit lease.
use crate::{
    commit::{
        completion_event::CompletionEvent, main_callbacks::ResultTaskRunner,
        property_tree_services::PropertyTreesOwnerId,
    },
    host::{assembly::*, ILayerizeEngine, LayerTreeCommit, LayerizeEngine},
    mutation::LayerizeMutation,
};
use compositor_values::{color4f::Color4f, compositor_config::CompositorConfig};
use std::{cell::Cell, rc::Rc, sync::Arc};

struct NoMainTasks;
impl ResultTaskRunner for NoMainTasks {
    fn PostTask(&self, _: Box<dyn FnOnce() + Send>) {}
}

struct RebindPaint {
    paint: MainPaintEngine,
    reject: Cell<bool>,
    values: Arc<dyn CpuPaintValueServices>,
    records: Cell<u32>,
}

impl IMainPaintEngine for RebindPaint {
    fn CreatePaintServices(
        &self,
        mut init: MainPaintInit,
    ) -> Result<Arc<MainPaintServices>, PaintConfigurationError> {
        init.features.paint_under_invalidation_checking = self.reject.replace(false);
        self.paint.BindPaintValues(init, self.values.clone())
    }

    fn ConvertPaintArtifactSubsetToRecord(
        &self,
        services: &MainPaintServices,
        artifact: Arc<PaintArtifact>,
        state: &paint::artifact::paint_property_tree::PropertyTreeState,
    ) -> CpuPaintRecord {
        assert!(Arc::ptr_eq(&services.PaintValues(), &self.values));
        self.records.set(self.records.get() + 1);
        self.paint
            .ConvertPaintArtifactSubsetToRecord(services, artifact, state)
    }
}

#[test]
fn supplied_paint_values_reach_recording_and_commit_after_retry() {
    use crate::testing::{color, rect, root, TestPaintArtifact};
    let params = crate::host::CreateMainHostParams(&CompositorConfig::default()).unwrap();
    let values = MainPaintEngine::default()
        .CreatePaintServices(MainPaintInit {
            features: params.paint_features,
            diagnostics: params.paint_diagnostics,
            allocator: Default::default(),
        })
        .unwrap()
        .PaintValues();
    let paint = Rc::new(RebindPaint {
        paint: MainPaintEngine::default(),
        reject: Cell::new(true),
        values,
        records: Cell::new(0),
    });
    let mut engine = LayerizeEngine::new(
        paint.clone(),
        Box::new(MainLayerTreeHostEngine::default()),
        Box::new(PaintArtifactCompositorEngine::default()),
    );
    let attach = |engine: &mut LayerizeEngine| {
        engine.Initialize(
            &CompositorConfig::default(),
            Default::default(),
            Arc::new(NoMainTasks),
            Default::default(),
        )
    };
    let error = attach(&mut engine)
        .err()
        .expect("invalid paint configuration");
    assert!(matches!(
        error
            .get_ref()
            .and_then(|e| e.downcast_ref::<PaintConfigurationError>()),
        Some(PaintConfigurationError::UnderInvalidationRasterBackendRequired)
    ));
    let mut threaded = attach(&mut engine).unwrap();
    assert!(Arc::ptr_eq(&threaded.init.paint_values, &paint.values));
    assert!(Arc::ptr_eq(&engine.Query().PaintValues(), &paint.values));
    threaded.proxy.Start(None);
    let state = root();
    let artifact = TestPaintArtifact::new()
        .chunk(&state)
        .rect_drawing(rect(0., 0., 8., 8.), color(1., 0., 0.))
        .build();
    let record = engine
        .Query()
        .ConvertPaintArtifactSubsetToRecord(artifact, &state);
    assert_eq!(paint.records.get(), 1);
    assert!(Arc::ptr_eq(
        record.buffer().unwrap().values(),
        &paint.values
    ));
    let owner = PropertyTreesOwnerId::FromOwnerValue(threaded.init.owner + 1);
    let (_, mut lease) = engine
        .WillCommit(true, owner, CompletionEvent::new(), false)
        .unwrap();
    let cc = lease.PaintServices();
    assert!(Arc::ptr_eq(&cc.PaintValues(), &paint.values));
    assert!(Arc::ptr_eq(&cc.Platform().Values(), &paint.values));
    lease.WithCommitContext(|_, _, _| {});
    drop(lease);
    engine.CommitComplete();
    threaded.proxy.Stop();
    engine.Shutdown();
}

struct ColoredHost(Rc<Cell<u32>>);

impl IMainLayerTreeHostEngine for ColoredHost {
    fn CreateLayerTreeHost(
        &mut self,
        mut init: MainLayerTreeHostInit,
    ) -> Box<dyn IMainLayerTreeHost> {
        self.0.set(self.0.get() + 1);
        init.params.background_color = Some(Color4f {
            red: 0.25,
            alpha: 1.,
            ..Default::default()
        });
        MainLayerTreeHostEngine::default().CreateLayerTreeHost(init)
    }
}

#[test]
fn selected_host_survives_rejection_and_reattaches_after_a_commit() {
    let starts = Rc::new(Cell::new(0));
    let mut engine = LayerizeEngine::new(
        Rc::new(MainPaintEngine::default()),
        Box::new(ColoredHost(starts.clone())),
        Box::new(PaintArtifactCompositorEngine::default()),
    );
    let attach = |engine: &mut LayerizeEngine, config: &CompositorConfig| {
        engine.Initialize(
            config,
            Default::default(),
            Arc::new(NoMainTasks),
            Default::default(),
        )
    };
    let invalid = CompositorConfig {
        thread: true,
        ..Default::default()
    };
    assert!(attach(&mut engine, &invalid).is_err());
    assert_eq!(starts.get(), 0);
    let mut previous_id = None;
    for start in 1..=2 {
        let mut threaded = attach(&mut engine, &Default::default()).unwrap();
        let id = threaded.init.owner;
        assert_eq!(id, engine.LayerTreeId());
        assert_ne!(previous_id.replace(id), Some(id));
        assert!(attach(&mut engine, &Default::default()).is_err());
        assert_eq!(starts.get(), start);
        threaded.proxy.Start(None);
        assert!(!engine.Query().HasResidentPaintArtifact());
        engine.Apply(LayerizeMutation::SetHaveScrollEventHandlers(true));
        let frame = engine.SourceFrameNumber();
        let owner = |n: u64| PropertyTreesOwnerId::FromOwnerValue(id + n);
        assert!(engine
            .WillCommit(false, owner(1), CompletionEvent::new(), false)
            .is_none());
        assert_eq!(engine.SourceFrameNumber(), frame + 1);
        let done = CompletionEvent::new();
        let (state, mut lease) = engine
            .WillCommit(true, owner(2), done.clone(), false)
            .unwrap();
        assert_eq!(state.background_color.red, 0.25);
        assert!(state.have_scroll_event_handlers);
        assert_eq!(state.source_frame_number, frame + 1);
        assert!(!done.IsSignaled());
        if start == 1 {
            lease.WithCommitContext(|state, _, host| {
                assert_eq!(host.0, id);
                assert!(state.root_layer.is_none());
            });
        }
        drop(lease);
        assert!(done.IsSignaled());
        assert_eq!(done.WasAbandoned(), start == 2);
        if start == 1 {
            engine.CommitComplete();
        }
        threaded.proxy.Stop();
        engine.Shutdown();
        engine.Shutdown();
    }
}

#[test]
fn unfinished_image_decode_fails_once_on_shutdown_or_drop() {
    for explicit_shutdown in [false, true] {
        let (mut active, mut threaded) = crate::runtime::main_host_params::CreateThreaded(
            Rc::new(MainPaintEngine::default()),
            &mut MainLayerTreeHostEngine::default(),
            &mut PaintArtifactCompositorEngine::default(),
            &CompositorConfig::default(),
            Default::default(),
            Arc::new(NoMainTasks),
            Default::default(),
        )
        .unwrap();
        threaded.proxy.Start(None);
        let result = Rc::new(Cell::new(None));
        let observed = result.clone();
        // Simulate a pending main-thread request after the impl has stopped.
        active.pending_image_decodes.insert(
            1,
            (
                Box::new(move |success| assert_eq!(observed.replace(Some(success)), None)),
                false,
            ),
        );
        threaded.proxy.Stop();
        if explicit_shutdown {
            active.Shutdown();
            assert_eq!(result.get(), Some(false));
            active.Shutdown();
        }
        drop(active);
        assert_eq!(result.get(), Some(false));
    }
}
