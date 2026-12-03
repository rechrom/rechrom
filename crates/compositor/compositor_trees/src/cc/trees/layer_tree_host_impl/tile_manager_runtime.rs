// LayerTreeHostImpl: the TileManager client runtime
// (cc/trees/layer_tree_host_impl.cc TileManagerClient,
// cc/tiles/tiles_with_resource_iterator.cc:13-103).
    use super::*;
    use compositor_tile::tile_types::TileManagerId;
    use crate::cc::tiles::tile_manager::TileManagerCommand;
    use compositor_tile::picture_layer_tiling_types::PictureLayerTilingQueries;
    use compositor_tile::tile_manager_services::{ResourceTileReleaseTraversal, TileStateNotification};
    use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureReadEnvironment;
    use crate::cc::trees::layer_tree_host_impl::host_picture::HostPictureTileServices;
    use compositor_layers::cc::layers::layer_impl::context::LayerImplPushContext;
    use compositor_layers::cc::layers::picture_layer_impl::context::PictureLayerReadHost;
    use compositor_layers::cc::layers::picture_layer_impl::context::PictureReleasedTileClient;
    use crate::cc::layers::layer_collections::LayerTracking;
    use crate::cc::layers::picture_layer_impl::PictureResourceTileNotificationParts;
    use crate::cc::tiles::picture_layer_tiling::PictureLayerTilingState;
    use crate::cc::tiles::tile::Tile;
    use crate::cc::tiles::tile_priority::GlobalStateThatImpactsTilePriority;
    use crate::cc::tiles::tiles_with_resource_iterator::ForEachResourceTileInPicture;
    use crate::runtime::types::CpuCompositorTypes;
    use crate::runtime::types::CpuSkiaBackend;
    use std::{collections::HashSet, marker::PhantomData, ops::ControlFlow};

    /// Only actual resident Host fields used by the source readonly query
    /// facade. The tree roles themselves are lent afresh for each source walk.
    pub struct TileReadFields<'a> {
        pub settings: &'a LayerTreeSettings,
        pub debug: &'a LayerTreeDebugState,
        pub caps: &'a RasterCapabilities,
        pub global: &'a GlobalStateThatImpactsTilePriority,
        pub high_res: &'a bool,
        pub viewport_priority: &'a Rect,
        pub external_viewport: &'a Rect,
        pub sink: &'a Option<HostImplFrameSinkId>,
        pub frame_tracker: &'a BeginFrameTracker,
        pub input: Option<InputHandlerView<'a>>,
        pub delegate: HostImplDelegateId,
        pub environment: &'a dyn HostPictureReadEnvironment,
        pub family: PhantomData<fn() -> SkRegion>,
    }
    impl TileReadFields<'_> {
        fn WithReadHost<Output>(
            &self,
            active: HostPictureTreeRead<'_>,
            pending: HostPictureTreeRead<'_>,
            recycle: HostPictureTreeRead<'_>,
            body: impl FnOnce(&dyn PictureLayerReadHost) -> Output,
        ) -> Output {
            let read = HostPictureReadHost {
                active: &active,
                pending: &pending,
                recycle: &recycle,
                settings: self.settings,
                debug: self.debug,
                caps: self.caps,
                global: self.global,
                high_res: self.high_res,
                viewport_priority: self.viewport_priority,
                external_viewport: self.external_viewport,
                sink: self.sink,
                frame_tracker: self.frame_tracker,
                input: self.input.as_ref().map(InputHandlerView::reborrow),
                delegate: self.delegate,
                environment: self.environment,
                ui_resources: &crate::cc::trees::layer_tree_host_impl::host_picture::EMPTY_HOST_UI_RESOURCES,
            };
            body(&read)
        }
    }
    /// Resource traversal excludes the manager and pool, which are executing
    /// the source call. All mutable references point to disjoint Host fields.
    pub struct ResourceTraversal<'a> {
        pub active: &'a mut LayerTreeImpl,
        pub pending: Option<&'a mut LayerTreeImpl>,
        pub recycle: Option<&'a LayerTreeImpl>,
        pub read: TileReadFields<'a>,
        pub notification: HostPictureNotificationParts<'a>,
    }
    struct ResourcePush<'a> {
        id: LayerTreeId,
        active: LayerTreeId,
        settings: &'a LayerTreeSettings,
        environment: &'a dyn HostPictureReadEnvironment,
        should_push: &'a mut BTreeSet<i32>,
        needs_update: &'a mut bool,
        family: PhantomData<fn() -> SkRegion>,
    }
    impl LayerImplPushContext for ResourcePush<'_> {
        fn id(&self) -> LayerTreeId {
            self.id
        }
        fn IsActiveTree(&self) -> bool {
            self.id == self.active
        }
        fn TreesInVizInClientProcess(&self) -> bool {
            self.settings
                .TreesInVizInClientProcess(self.environment.SettingsFeatures())
        }
        fn IsCCSlimmingEnabled(&self) -> bool {
            self.environment.IsCCSlimmingEnabled()
        }
        fn AddLayerShouldPushProperties(&mut self, id: i32) {
            self.should_push.insert(id);
        }
        fn set_needs_update_draw_properties(&mut self) {
            *self.needs_update = true;
        }
    }
    struct CurrentPictureNotification<'a, 'p> {
        picture: &'a mut PictureResourceTileNotificationParts<'p>,
        push: &'a mut dyn LayerImplPushContext,
    }
    impl PictureReleasedTileClient
        for CurrentPictureNotification<'_, '_>
    {
        fn NotifyReleasedTile(&mut self, tile: &Tile) {
            self.picture.NotifyReleasedTile(tile, self.push)
        }
        fn layer(&self) -> &dyn crate::cc::trees::layer_tree_host_impl::services::PictureLayerDisplayRead {
            self.picture.layer()
        }
        fn should_batch_updated_tiles(&self) -> bool {
            self.picture.should_batch_updated_tiles()
        }
    }
    struct CurrentResourceNotification<'a, 'p, 'h> {
        host: &'a mut HostPictureNotificationParts<'h>,
        tiling: &'a PictureLayerTilingState,
        picture: CurrentPictureNotification<'a, 'p>,
    }
    impl TileStateNotification
        for CurrentResourceNotification<'_, '_, '_>
    {
        fn NotifyTileStateChanged(&mut self, tile: &Tile, damage: bool, redraw: bool) {
            self.host
                .Notify(self.tiling, Some(&mut self.picture), tile, damage, redraw)
        }
    }
    fn VisitResourceTree(
        tree: &mut LayerTreeImpl,
        active_id: LayerTreeId,
        read: &TileReadFields<'_>,
        queries: &dyn PictureLayerTilingQueries,
        notification: &mut HostPictureNotificationParts<'_>,
        visited: &mut HashSet<compositor_tile::tile_types::TileId>,
        callback: &mut dyn FnMut(
            &mut Tile,
            bool,
            &mut dyn TileStateNotification,
        ) -> ControlFlow<()>,
    ) -> ControlFlow<()> {
        let (layers, fields) = tree.SplitLayerTreeFields();
        layers.WithStorageAndTracking(|storage, tracking| {
            let mut push = ResourcePush {
                id: fields.id,
                active: active_id,
                settings: read.settings,
                environment: read.environment,
                should_push: tracking.should_push_properties,
                needs_update: fields.needs_update_draw_properties,
                family: PhantomData,
            };
            storage.ForEachPictureLayer(&mut |picture| {
                ForEachResourceTileInPicture(
                    picture,
                    visited,
                    &mut |tile, state, current_picture| {
                        let occluded =
                            current_picture.IsTileOccluded(tile, state, queries);
                        let mut current = CurrentResourceNotification {
                            host: notification,
                            tiling: state,
                            picture: CurrentPictureNotification {
                                picture: current_picture,
                                push: &mut push,
                            },
                        };
                        callback(tile, occluded, &mut current)
                    },
                )
            })
        })
    }
    impl ResourceTileReleaseTraversal for ResourceTraversal<'_> {
        fn ForEachResourceTile(
            &mut self,
            callback: &mut dyn FnMut(
                &mut Tile,
                bool,
                &mut dyn TileStateNotification,
            ) -> ControlFlow<()>,
        ) -> ControlFlow<()> {
            let mut visited = HashSet::new();
            let active_id = self.active.id;
            let pending_id = self.pending.as_ref().map(|tree| tree.id);
            let recycle_id = self.recycle.map(|tree| tree.id);
            // During this source phase only the selected active receiver is
            // reserved. Twin queries borrow the actual pending tree directly.
            self.read.WithReadHost(
                HostPictureTreeRead {
                    id: Some(active_id),
                    tree: None,
                },
                HostPictureTreeRead {
                    id: pending_id,
                    tree: self.pending.as_deref(),
                },
                HostPictureTreeRead {
                    id: recycle_id,
                    tree: self.recycle,
                },
                |host| {
                    let queries = HostPictureSiblingQueries {
                        active: None,
                        pending: self
                            .pending
                            .as_deref()
                            .map(|tree| HostPictureSiblingTree { tree, host }),
                        recycle: self
                            .recycle
                            .map(|tree| HostPictureSiblingTree { tree, host }),
                    };
                    VisitResourceTree(
                        self.active,
                        active_id,
                        &self.read,
                        &queries,
                        &mut self.notification,
                        &mut visited,
                        callback,
                    )
                },
            )?;
            if let Some(pending) = self.pending.as_deref_mut() {
                self.read.WithReadHost(
                    HostPictureTreeRead {
                        id: Some(active_id),
                        tree: Some(self.active),
                    },
                    HostPictureTreeRead {
                        id: pending_id,
                        tree: None,
                    },
                    HostPictureTreeRead {
                        id: recycle_id,
                        tree: self.recycle,
                    },
                    |host| {
                        let queries = HostPictureSiblingQueries {
                            active: Some(HostPictureSiblingTree {
                                tree: self.active,
                                host,
                            }),
                            pending: None,
                            recycle: self
                                .recycle
                                .map(|tree| HostPictureSiblingTree { tree, host }),
                        };
                        VisitResourceTree(
                            pending,
                            active_id,
                            &self.read,
                            &queries,
                            &mut self.notification,
                            &mut visited,
                            callback,
                        )
                    },
                )?;
            }
            ControlFlow::Continue(())
        }
    }
    use compositor_tile::tile_manager_services::TileManagerImageFrameClient;
    use compositor_tile::{
        picture_layer_tiling_types::{PendingInvalidationId, PictureLayerTilingClientId},
        tile_types::{PictureLayerTilingId, TileId},
    };
    use crate::cc::tiles::{
        picture_layer_tiling::PictureLayerTiling,
        picture_layer_tiling_set::PictureLayerTilingSet,
        raster_tile_priority_queue::{PictureLayerTilingSetId, RasterQueueContext},
    };

    /// Native per-call manager context. In particular this object cannot borrow
    /// `tile_manager_` itself: that canonical owner is the source receiver.
    pub struct Runtime<'a> {
        pub owner: LayerTreeHostId,
        pub active: &'a mut Option<Box<LayerTreeImpl>>,
        pub pending: &'a mut Option<Box<LayerTreeImpl>>,
        pub recycle: &'a mut Option<Box<LayerTreeImpl>>,
        pub settings: &'a LayerTreeSettings,
        pub debug: &'a LayerTreeDebugState,
        pub caps: &'a RasterCapabilities,
        pub global: &'a GlobalStateThatImpactsTilePriority,
        pub high_res: &'a bool,
        pub viewport_priority: &'a Rect,
        pub external_viewport: &'a Rect,
        pub sink: &'a Option<HostImplFrameSinkId>,
        pub frame_tracker: &'a BeginFrameTracker,
        pub input: Option<InputHandlerView<'a>>,
        pub delegate: HostImplDelegateId,
        pub pool: &'a mut Option<Box<crate::cc::resources::resource_pool::ResourcePool>>,
        pub provider: &'a mut Option<Box<crate::runtime::host_owners::ClientResourceProvider>>,
        pub layer_context: &'a mut Option<Box<crate::runtime::host_owners::LayerContext>>,
        pub monitors: &'a BTreeSet<HostImplLatencyMonitorId>,
        pub events: &'a mut crate::runtime::host_owners::EventsMetricsManager,
        pub pending_fully_painted: &'a bool,
        pub likely_draw: &'a mut bool,
        pub image_cache: &'a mut Option<
            Box<ImageDecodeCacheHolder<crate::runtime::host_owners::ImageDecodeFactory>>,
        >,
        pub compositor_visibility:
            &'a mut Option<Box<crate::runtime::host_owners::ContextVisibility>>,
        pub worker_visibility: &'a mut Option<Box<crate::runtime::host_owners::ContextVisibility>>,
        pub image_frame: ImageFrameFields<'a>,
        pub execution: &'a mut crate::runtime::tile_execution::TileExecution,
        pub raster_provider: &'a mut Option<Box<crate::runtime::host_owners::RasterBufferProvider>>,
        pub raster_queries: &'a mut Option<Box<crate::runtime::host_owners::RasterQueryQueue>>,
        pub services: &'a mut dyn HostImplServices,
        // C++ carries direct PictureLayerTiling*/PictureLayerImpl* identities.
        // Resolve the Rust IDs once per native TileManager call so hot raster
        // queue iteration keeps the same O(1) owner lookup semantics instead
        // of rescanning every layer for every tile.
        pub picture_locations: HashMap<PictureLayerTilingClientId, (LayerTreeId, i32)>,
        pub tiling_locations: HashMap<PictureLayerTilingId, (LayerTreeId, i32)>,
        pub tiling_set_locations: HashMap<PictureLayerTilingSetId, (LayerTreeId, i32)>,
    }
    impl Runtime<'_> {
        fn ReadFields(&self) -> TileReadFields<'_> {
            TileReadFields {
                settings: self.settings,
                debug: self.debug,
                caps: self.caps,
                global: self.global,
                high_res: self.high_res,
                viewport_priority: self.viewport_priority,
                external_viewport: self.external_viewport,
                sink: self.sink,
                frame_tracker: self.frame_tracker,
                input: self.input.as_ref().map(InputHandlerView::reborrow),
                delegate: self.delegate,
                environment: self.services.PictureReadEnvironment(),
                family: PhantomData,
            }
        }
        fn WithQueries<Output>(
            &self,
            body: impl FnOnce(&HostPictureSiblingQueries<'_>) -> Output,
        ) -> Output {
            let read = self.ReadFields();
            read.WithReadHost(
                HostPictureTreeRead {
                    id: self.active.as_ref().map(|t| t.id),
                    tree: self.active.as_deref(),
                },
                HostPictureTreeRead {
                    id: self.pending.as_ref().map(|t| t.id),
                    tree: self.pending.as_deref(),
                },
                HostPictureTreeRead {
                    id: self.recycle.as_ref().map(|t| t.id),
                    tree: self.recycle.as_deref(),
                },
                |host| {
                    let queries = HostPictureSiblingQueries {
                        active: self
                            .active
                            .as_deref()
                            .map(|tree| HostPictureSiblingTree { tree, host }),
                        pending: self
                            .pending
                            .as_deref()
                            .map(|tree| HostPictureSiblingTree { tree, host }),
                        recycle: self
                            .recycle
                            .as_deref()
                            .map(|tree| HostPictureSiblingTree { tree, host }),
                    };
                    body(&queries)
                },
            )
        }
        fn CheckClient(&self, client: compositor_tile::tile_manager_services::TileManagerClientId) {
            assert_eq!(
                client.0, self.owner.0,
                "source TileManager client is this actual Host"
            );
        }
        fn FindPictureIn<'a>(
            trees: [Option<&'a LayerTreeImpl>; 3],
            locations: &HashMap<PictureLayerTilingClientId, (LayerTreeId, i32)>,
            client: PictureLayerTilingClientId,
        ) -> (
            &'a crate::cc::layers::picture_layer_impl::PictureLayerImpl,
            &'a LayerTreeImpl,
        ) {
            let &(tree_id, layer_id) = locations
                .get(&client)
                .expect("native Picture client pointer must belong to a current resident tree");
            let tree = trees
                .into_iter()
                .flatten()
                .find(|tree| tree.id == tree_id)
                .expect("indexed Picture tree must remain resident for the manager call");
            let picture = tree
                .LayerById(layer_id)
                .and_then(|layer| layer.AsPictureLayer())
                .expect("indexed Picture layer must remain resident for the manager call");
            debug_assert_eq!(picture.identity().stable as u64, client.0);
            (picture, tree)
        }
        fn FindTilingIn<'a>(
            trees: [Option<&'a LayerTreeImpl>; 3],
            locations: &HashMap<PictureLayerTilingId, (LayerTreeId, i32)>,
            id: PictureLayerTilingId,
        ) -> &'a PictureLayerTiling {
            let &(tree_id, layer_id) = locations
                .get(&id)
                .expect("native tiling pointer must belong to a current resident tree");
            trees
                .into_iter()
                .flatten()
                .find(|tree| tree.id == tree_id)
                .and_then(|tree| tree.LayerById(layer_id))
                .and_then(|layer| layer.AsPictureLayer())
                .and_then(|picture| picture.picture_layer_tiling_set().TilingByIdIfPresent(id))
                .expect("indexed tiling must remain resident for the manager call")
        }
        fn TilingMutableIn<'a>(
            trees: [Option<&'a mut LayerTreeImpl>; 3],
            locations: &HashMap<PictureLayerTilingId, (LayerTreeId, i32)>,
            id: PictureLayerTilingId,
        ) -> &'a mut PictureLayerTiling {
            let &(tree_id, layer_id) = locations
                .get(&id)
                .expect("native mutable tiling pointer must belong to a current resident tree");
            trees
                .into_iter()
                .flatten()
                .find(|tree| tree.id == tree_id)
                .and_then(|tree| tree.LayerByIdMutable(layer_id))
                .and_then(|layer| layer.AsPictureLayerMut())
                .map(|picture| picture.picture_layer_tiling_set_mut().TilingByIdMut(id))
                .expect("indexed mutable tiling must remain resident for the manager call")
        }
    }
    impl PictureLayerTilingQueries for Runtime<'_> {
        fn WithClient(
            &self,
            id: PictureLayerTilingClientId,
            callback: &mut dyn FnMut(
                &dyn crate::cc::tiles::picture_layer_tiling::PictureLayerTilingClient,
            ),
        ) {
            self.WithQueries(|queries| queries.WithClient(id, callback))
        }
        fn PaintWorkletRecordsForClient(&self,id:PictureLayerTilingClientId)->&compositor_layers::cc::layers::picture_layer_impl::context::PaintWorkletRecordMap::<crate::runtime::paint::CpuWorkletInput, crate::runtime::paint::CpuPaintRecord<crate::runtime::skia::SkRegion>>{
            Self::FindPictureIn(
                [
                    self.active.as_deref(),
                    self.pending.as_deref(),
                    self.recycle.as_deref(),
                ],
                &self.picture_locations,
                id,
            )
            .0
            .GetPaintWorkletRecordMap()
        }
        fn TilingById(&self, id: PictureLayerTilingId) -> &PictureLayerTiling {
            let result = Self::FindTilingIn(
                [
                    self.active.as_deref(),
                    self.pending.as_deref(),
                    self.recycle.as_deref(),
                ],
                &self.tiling_locations,
                id,
            );
            result
        }
        fn IsClientOnActiveOrPendingTree(&self, id: PictureLayerTilingClientId) -> bool {
            // Source PictureLayerImpl::GetPendingOrActiveTwinLayer is a
            // nullable residency test. A twin from the tree just recycled by
            // activation is expected to miss; it must not enter the strict
            // dereference helper used by methods whose precondition is a live
            // resident owner.
            [self.active.as_deref(), self.pending.as_deref()]
                .into_iter()
                .flatten()
                .any(|tree| {
                    tree.picture_layers()
                        .any(|picture| picture.identity().stable as u64 == id.0)
                })
        }
        fn TilingStateForClientAndScale(
            &self,
            id: PictureLayerTilingClientId,
            scale: f32,
        ) -> Option<&PictureLayerTilingState> {
            Self::FindPictureIn(
                [
                    self.active.as_deref(),
                    self.pending.as_deref(),
                    self.recycle.as_deref(),
                ],
                &self.picture_locations,
                id,
            )
            .0
            .picture_layer_tiling_set()
            .FindTilingWithScaleKeyRef(scale)
            .map(|tiling| &**tiling)
        }
        fn PendingInvalidationById(&self, id: PendingInvalidationId) -> &Region<SkRegion> {
            Self::FindPictureIn(
                [
                    self.active.as_deref(),
                    self.pending.as_deref(),
                    self.recycle.as_deref(),
                ],
                &self.picture_locations,
                PictureLayerTilingClientId(id.0),
            )
            .0
            .InvalidationForTesting()
        }
    }
    impl RasterQueueContext for Runtime<'_> {
        fn TilingSetById(&self, id: PictureLayerTilingSetId) -> &PictureLayerTilingSet {
            let &(tree_id, layer_id) = self
                .tiling_set_locations
                .get(&id)
                .expect("native tiling-set pointer must belong to a current resident tree");
            [
                self.active.as_deref(),
                self.pending.as_deref(),
                self.recycle.as_deref(),
            ]
            .into_iter()
            .flatten()
            .find(|tree| tree.id == tree_id)
            .and_then(|tree| tree.LayerById(layer_id))
            .and_then(|layer| layer.AsPictureLayer())
            .map(|picture| picture.picture_layer_tiling_set())
            .expect("indexed tiling set must remain resident for the manager call")
        }
        fn IsCCSlimmingEnabled(&self) -> bool {
            self.services.PictureReadEnvironment().IsCCSlimmingEnabled()
        }
    }

    pub struct ImageFrameFields<'a> {
        pub settings: &'a LayerTreeSettings,
        pub animation: &'a Option<Box<ImageAnimationController>>,
    }
    impl TileManagerImageFrameClient for ImageFrameFields<'_> {
        fn GetFrameIndexForImage(
            &self,
            image: &crate::runtime::paint::CpuPaintImage,
            tree: compositor_layers::cc::trees::image_animation_controller::image_animation::WhichTree,
        ) -> usize {
            GetFrameIndexForImageForLiveParts(image, tree, self.settings, self.animation)
        }
    }

    use compositor_resource::resource_pool_boundary::{
        PoolClockId, PoolSharedImageInterface, ResourcePoolId,
    };
    use compositor_tile::tile_types::{TileTraceContext, TileTraceId};
    use compositor_tile::tile_manager_services::*;
    use compositor_values::task_runner::OnceClosure;
    use compositor_values::task_runner::RepeatingClosure;
    use compositor_values::task_runner::SequencedTaskRunner;
    use compositor_scheduler::TimeDelta;
    use compositor_scheduler::TimeTicks;
    use crate::cc::resources::resource_pool::{InUsePoolResource, ResourcePool};
    use crate::runtime::{
        execution::EngineTask,
        paint::{CpuPlaybackImageProvider, CpuWorkletProvider},
        resources::RasterColorSpace,
    };
    use std::sync::{Arc, Weak};
    impl TileManagerInitialization for Runtime<'_> {
        fn CreateImageController(
            &mut self,
            origin: Arc<dyn SequencedTaskRunner>,
            worker: Arc<dyn SequencedTaskRunner>,
            owner: compositor_tile::tile_types::TileManagerId,
        ) -> ImageControllerId {
            self.execution.CreateImageController(origin, worker, owner)
        }
        fn CreateDecodedImageTracker(
            &mut self,
            controller: ImageControllerId,
            origin: Arc<dyn SequencedTaskRunner>,
        ) -> DecodedImageTrackerId {
            self.execution.CreateDecodedImageTracker(controller, origin)
        }
        fn CreateCheckerImageTracker(
            &mut self,
            controller: ImageControllerId,
            owner: compositor_tile::tile_types::TileManagerId,
            enabled: bool,
            min: usize,
        ) -> CheckerImageTrackerId {
            self.execution
                .CreateCheckerImageTracker(controller, owner, enabled, min)
        }
        fn HasCurrentDefaultTaskRunner(&self) -> bool {
            self.execution.HasCurrentDefaultTaskRunner()
        }
        fn RegisterDumpProvider(&mut self, owner: compositor_tile::tile_types::TileManagerId, name: &str) {
            self.execution.RegisterDumpProvider(owner, name)
        }
        fn RepeatingCommand(
            &self,
            owner: compositor_tile::tile_types::TileManagerId,
            alive: Weak<()>,
            command: crate::cc::tiles::tile_manager::TileManagerCommand,
        ) -> RepeatingClosure {
            self.execution.RepeatingCommand(owner, alive, command)
        }
    }
    impl TileTraceContext for Runtime<'_> {
        fn MakeDictIntoImplicitSnapshotWithCategory<V: PropertyTrace>(
            &self,
            category: &str,
            value: &mut V,
            name: &str,
            id: TileTraceId,
        ) {
            self.execution
                .MakeDictIntoImplicitSnapshotWithCategory(category, value, name, id)
        }
        fn TraceTileDeleted(&self, category: &str, event: &str, id: TileTraceId, flow: &str) {
            self.execution.TraceTileDeleted(category, event, id, flow)
        }
    }
    // Source: cc/raster/zero_copy_raster_buffer_provider.cc:190. There is no
    // deferred GPU command stream in the native CPU provider.
    struct RasterFlush;
    impl crate::cc::tiles::tile_manager::TileManagerRasterFlush for RasterFlush {
        fn FlushTileRasterGraphiteCommands(&self) {}
    }
    impl Runtime<'_> {
        fn CheckRasterProvider(&self, id: RasterBufferProviderId) {
            let provider = self
                .raster_provider
                .as_deref()
                .expect("source raster provider");
            assert_eq!(
                id.0, provider as *const _ as usize as u64,
                "same native source raster provider"
            );
        }
        fn ResourcePool(&self, id: ResourcePoolId) -> &ResourcePool {
            let pool = self.pool.as_deref().expect("source resource pool");
            assert_eq!(pool.identity(), id, "same native resident resource pool");
            pool
        }
        fn ResourcePoolMutable(&mut self, id: ResourcePoolId) -> &mut ResourcePool {
            let pool = self.pool.as_deref_mut().expect("source resource pool");
            assert_eq!(pool.identity(), id, "same native resident resource pool");
            pool
        }
        fn RasterBufferProvider(
            &mut self,
            id: RasterBufferProviderId,
        ) -> &mut dyn RasterBufferProvider {
            self.CheckRasterProvider(id);
            self.raster_provider.as_deref_mut().unwrap().0.as_mut()
        }
        fn ImageController(&mut self, id: ImageControllerId) -> &mut dyn ImageController {
            self.execution.images.ImageController(id)
        }
        fn DecodedImageTracker(
            &mut self,
            id: DecodedImageTrackerId,
        ) -> &mut dyn DecodedImageTracker {
            self.execution.images.DecodedImageTracker(id)
        }
        fn CheckerImageTracker(
            &mut self,
            id: CheckerImageTrackerId,
        ) -> &mut dyn CheckerImageTracker {
            self.execution.images.CheckerImageTracker(id)
        }
        fn DestroyImageController(&mut self, id: ImageControllerId) {
            self.execution.images.DestroyImageController(id)
        }
        fn DestroyDecodedImageTracker(&mut self, id: DecodedImageTrackerId) {
            self.execution.images.DestroyDecodedImageTracker(id)
        }
        fn DestroyCheckerImageTracker(&mut self, id: CheckerImageTrackerId) {
            self.execution.images.DestroyCheckerImageTracker(id)
        }
        fn CreatePlaybackImageProvider(
            &mut self,
            cache: Option<ImageDecodeCacheId>,
            target: &crate::runtime::paint::TargetColorParams,
            settings: PlaybackImageProviderSettings,
        ) -> CpuPlaybackImageProvider<SkRegion> {
            self.execution
                .images
                .CreatePlaybackImageProvider(cache, target, settings)
        }
        fn CreatePaintWorkletImageProvider(
            &mut self,
            records:compositor_layers::cc::layers::picture_layer_impl::context::PaintWorkletRecordMap<crate::runtime::paint::CpuWorkletInput, crate::runtime::paint::CpuPaintRecord<crate::runtime::skia::SkRegion>>,
        ) -> CpuWorkletProvider<SkRegion> {
            self.execution
                .images
                .CreatePaintWorkletImageProvider(records)
        }
        fn AcquireRasterBufferForResource(
            &mut self,
            provider: RasterBufferProviderId,
            pool_id: ResourcePoolId,
            resource: &InUsePoolResource,
            content: u64,
            previous: u64,
        ) -> Option<compositor_tile::tile_types::RasterBuffer> {
            self.CheckRasterProvider(provider);
            let pool = self.pool.as_deref_mut().expect("source resource pool");
            assert_eq!(pool.identity(), pool_id, "same source pool");
            self.raster_provider
                .as_deref_mut()
                .unwrap()
                .0
                .AcquireBufferForRaster(resource, pool, content, previous)
        }
        fn RasterQueryCapability(
            &self,
            id: RasterQueryQueueId,
        ) -> Arc<dyn crate::cc::tiles::tile_manager::TileManagerRasterQueryQueue> {
            let query = self
                .raster_queries
                .as_deref()
                .expect("source raster query queue exists");
            assert_eq!(
                id.0, query as *const _ as usize as u64,
                "same native query queue"
            );
            query.0.clone()
        }
        fn CheckRasterFinishedQueries(&mut self, id: RasterQueryQueueId) -> bool {
            self.RasterQueryCapability(id).CheckRasterFinishedQueries()
        }
        fn RasterFlushCapability(
            &self,
            id: RasterBufferProviderId,
        ) -> Arc<dyn crate::cc::tiles::tile_manager::TileManagerRasterFlush> {
            self.CheckRasterProvider(id);
            Arc::new(RasterFlush)
        }
        fn TestSharedImageInterface(&self) -> &dyn PoolSharedImageInterface {
            &self.execution.shared_images
        }
        fn TaskManagerServices(
            &self,
        ) -> Arc<dyn compositor_raster::raster_task::TileTaskManagerServices> {
            self.execution.diagnostics.clone()
        }
        fn GraphTrace(&self) -> &dyn crate::cc::tiles::tile_manager::TileManagerGraphTrace {
            self.execution.diagnostics.as_ref()
        }
        fn OnceCommand(
            &self,
            owner: compositor_tile::tile_types::TileManagerId,
            alive: Weak<()>,
            command: crate::cc::tiles::tile_manager::TileManagerCommand,
        ) -> OnceClosure {
            let commands = self.execution.commands.clone();
            Box::new(move || {
                if alive.strong_count() != 0 {
                    commands.Push(EngineTask::Tile {
                        owner,
                        alive,
                        command,
                    });
                }
            })
        }
        fn AllTilesDoneCommand(
            &self,
            owner: compositor_tile::tile_types::TileManagerId,
            alive: Weak<()>,
            start: TimeTicks,
        ) -> Box<dyn FnOnce(bool) + Send> {
            let commands = self.execution.commands.clone();
            Box::new(move |all_tiles_done| {
                if alive.strong_count() != 0 {
                    commands.Push(EngineTask::TileTasksFinished {
                        owner,
                        alive,
                        start,
                        all_tiles_done,
                    });
                }
            })
        }
        fn FeatureEnabled(&self, feature: TileManagerFeature) -> bool {
            let config = &self.execution.config;
            match feature {
                TileManagerFeature::ReclaimPrepaintTilesWhenIdle => {
                    config.reclaim_prepaint_when_idle
                }
                TileManagerFeature::ReclaimOldPrepaintTiles => config.reclaim_old_prepaint,
                TileManagerFeature::TileOOMFreezeMitigation => config.tile_oom_freeze_mitigation,
            }
        }
        fn ReclaimDelayInSeconds(&self) -> i64 {
            self.execution.config.reclaim_delay_seconds
        }
        fn Now(&self) -> TimeTicks {
            self.execution.origin.Now()
        }
        fn NowWithClock(&self, clock: PoolClockId) -> TimeTicks {
            assert_eq!(
                clock,
                PoolClockId(1),
                "CPU pool uses its injected default monotonic clock"
            );
            self.Now()
        }
        fn ShouldRecordSubsampledMetric(&self, rate: f32) -> bool {
            self.services.ShouldRecordSubsampledMetric(rate as f64)
        }
        fn UnregisterDumpProvider(&mut self, owner: compositor_tile::tile_types::TileManagerId) {
            self.execution.diagnostics.events.Emit(
                "compositor.tile_manager",
                format!("unregister_dump owner={}", owner.0),
            );
        }
        fn TraceScope(&self, event: &'static str) -> Box<dyn TileManagerTraceScope> {
            Box::new(self.execution.diagnostics.Scope(event))
        }
        fn TraceScopeWithArgs(
            &self,
            event: &'static str,
            arguments: impl FnOnce() -> Vec<TileManagerTraceArgument>,
        ) -> Box<dyn TileManagerTraceScope> {
            if self.execution.config.trace_enabled {
                for argument in arguments() {
                    let message = match argument {
                        TileManagerTraceArgument::Unsigned(name, value) => {
                            format!("{event} {name}={value}")
                        }
                        TileManagerTraceArgument::String(name, value) => {
                            format!("{event} {name}={value}")
                        }
                    };
                    self.execution
                        .diagnostics
                        .events
                        .Emit("compositor.tile_manager", message);
                }
            }
            self.TraceScope(event)
        }
        fn TraceBeginDefault(&self, event: &'static str) {
            if self.execution.config.trace_enabled {
                self.execution
                    .diagnostics
                    .events
                    .Emit("compositor.tile_manager", format!("{event} begin"));
            }
        }
        fn TraceEndWithState(
            &self,
            state: impl FnOnce() -> layerize_commit::property_types::TracedValueJSON,
        ) {
            if self.execution.config.trace_enabled {
                self.execution
                    .diagnostics
                    .events
                    .Emit("compositor.tile_manager", state().ToFormattedJSON());
            }
        }
        fn TraceBeginOnTrack(&self, event: &'static str, track: TileManagerTraceTrack) {
            if self.execution.config.trace_enabled {
                self.execution.diagnostics.events.Emit(
                    "compositor.tile_manager",
                    format!("{event} begin {}:{}", track.name, track.owner.0),
                );
            }
        }
        fn TraceEndOnTrack(&self, track: TileManagerTraceTrack) {
            if self.execution.config.trace_enabled {
                self.execution.diagnostics.events.Emit(
                    "compositor.tile_manager",
                    format!("end {}:{}", track.name, track.owner.0),
                );
            }
        }
        fn TraceInstantOnTrack(
            &self,
            event: &'static str,
            track: TileManagerTraceTrack,
            state: impl FnOnce() -> Option<layerize_commit::property_types::TracedValueJSON>,
        ) {
            if self.execution.config.trace_enabled {
                self.execution.diagnostics.events.Emit(
                    "compositor.tile_manager",
                    format!(
                        "{event} {}:{} {}",
                        track.name,
                        track.owner.0,
                        state().map(|v| v.ToFormattedJSON()).unwrap_or_default()
                    ),
                );
            }
        }
        fn TraceInstant(
            &self,
            event: &'static str,
            state: impl FnOnce() -> Option<layerize_commit::property_types::TracedValueJSON>,
        ) {
            if self.execution.config.trace_enabled {
                self.execution.diagnostics.events.Emit(
                    "compositor.tile_manager",
                    format!(
                        "{event} {}",
                        state().map(|v| v.ToFormattedJSON()).unwrap_or_default()
                    ),
                );
            }
        }
        fn LogError(&self, message: &'static str) {
            self.execution
                .diagnostics
                .events
                .Emit("compositor.error", message.to_owned());
        }
        fn HistogramBoolean(&self, name: &'static str, value: bool) {
            self.execution
                .diagnostics
                .events
                .HistogramCount(name, if value { 1.0 } else { 0.0 });
        }
        fn HistogramMemoryMB(&self, name: &'static str, value: i64) {
            self.execution
                .diagnostics
                .events
                .HistogramCount(name, value as f32);
        }
        fn HistogramDuration(
            &self,
            name: &'static str,
            value: TimeDelta,
            _min: TimeDelta,
            _max: TimeDelta,
            _buckets: usize,
        ) {
            self.execution.diagnostics.events.HistogramTime(name, value);
        }
    }
    use crate::cc::tiles::eviction_tile_priority_queue::EvictionTilePriorityQueue;
    use crate::cc::tiles::raster_tile_priority_queue::{RasterTilePriorityQueue, Type};
    use crate::cc::tiles::tile_priority::{TreePriority, WhichTree};
    struct CurrentFullPictureNotification<'a, 'p> {
        parts:
            &'a mut crate::cc::layers::picture_layer_impl::PictureTileNotificationParts<'p>,
        push: &'a mut dyn LayerImplPushContext,
    }
    impl HostPictureNotification
        for CurrentFullPictureNotification<'_, '_>
    {
        fn NotifyTileStateChanged(&mut self, tile: &Tile, damage: bool) {
            self.parts.Notify(tile, damage, self.push)
        }
        fn layer(&self) -> &dyn PictureLayerDisplayRead {
            self.parts.layer()
        }
        fn should_batch_updated_tiles(&self) -> bool {
            self.parts.should_batch_updated_tiles()
        }
    }
    impl Runtime<'_> {
        fn TileByIdMutable(&mut self, id: TileId) -> &mut Tile {
            Self::TilingMutableIn(
                [
                    self.active.as_deref_mut(),
                    self.pending.as_deref_mut(),
                    self.recycle.as_deref_mut(),
                ],
                &self.tiling_locations,
                id.tiling,
            )
            .TileByIdMutable(id)
        }
        fn TileAndPool(
            &mut self,
            id: TileId,
            pool: ResourcePoolId,
        ) -> (&mut Tile, &mut ResourcePool) {
            let pool_ref = self.pool.as_deref_mut().expect("source pool");
            assert_eq!(pool_ref.identity(), pool);
            let tiling = Self::TilingMutableIn(
                [
                    self.active.as_deref_mut(),
                    self.pending.as_deref_mut(),
                    self.recycle.as_deref_mut(),
                ],
                &self.tiling_locations,
                id.tiling,
            );
            (tiling.TileByIdMutable(id), pool_ref)
        }
        fn TileRasterSourceAndPool(&mut self,id:TileId,source:PictureLayerTilingId,pool:ResourcePoolId)->(&Tile,&crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion>,&mut ResourcePool){
            let pool_ref = self.pool.as_deref_mut().expect("source pool");
            assert_eq!(pool_ref.identity(), pool);
            let trees = [
                self.active.as_deref(),
                self.pending.as_deref(),
                self.recycle.as_deref(),
            ];
            let tile = Self::FindTilingIn(trees, &self.tiling_locations, id.tiling).TileById(id);
            let source = Self::FindTilingIn(trees, &self.tiling_locations, source)
                .raster_source()
                .as_deref()
                .expect("source raster source");
            (tile, source, pool_ref)
        }
        fn ImagePartitionParts(
            &mut self,
            source: PictureLayerTilingId,
            id: TileId,
            rect: Rect,
            client: TileManagerClientId,
            checker: CheckerImageTrackerId,
        ) -> ImagePartitionParts<'_> {
            self.CheckClient(client);
            let tiling = Self::FindTilingIn(
                [
                    self.active.as_deref(),
                    self.pending.as_deref(),
                    self.recycle.as_deref(),
                ],
                &self.tiling_locations,
                source,
            );
            let (picture, _) = Self::FindPictureIn(
                [
                    self.active.as_deref(),
                    self.pending.as_deref(),
                    self.recycle.as_deref(),
                ],
                &self.picture_locations,
                tiling.client(),
            );
            ImagePartitionParts {
                tile: Self::FindTilingIn(
                    [
                        self.active.as_deref(),
                        self.pending.as_deref(),
                        self.recycle.as_deref(),
                    ],
                    &self.tiling_locations,
                    id.tiling,
                )
                .TileById(id),
                tile_tiling: tiling,
                images: picture.GetDiscardableImagesInRect(&rect),
                client: &self.image_frame,
                checker: self.execution.images.CheckerImageTracker(checker),
            }
        }
        fn GetTileFormat(
            &self,
            client: TileManagerClientId,
        ) -> compositor_resource::resource_types::SharedImageFormat {
            self.CheckClient(client);
            self.caps.tile_format
        }
        fn GetTargetColorParams(
            &self,
            client: TileManagerClientId,
            usage: ContentColorUsage,
        ) -> HostTargetColorParams<RasterColorSpace> {
            self.CheckClient(client);
            TargetColorParamsForHost(*self.sink, usage, self.services, || {
                self.pending
                    .as_deref()
                    .or(self.active.as_deref())
                    .map(|tree| tree.display_color_spaces().clone())
                    .unwrap_or_default()
            })
        }
        fn GetMSAASampleCountForRaster(
            &self,
            client: TileManagerClientId,
            list: &crate::runtime::paint::ContentDisplayItemList<SkRegion>,
        ) -> i32 {
            self.CheckClient(client);
            RasterMSAASampleCountForHost(
                list,
                self.caps,
                self.settings,
                || self.services.PictureReadEnvironment().IsLowEndDevice(),
                || {
                    self.pending
                        .as_deref()
                        .or(self.active.as_deref())
                        .expect("source scale tree")
                        .device_scale_factor()
                },
            )
        }
        fn IsResourceReadyToDrawForTile(
            &mut self,
            provider: RasterBufferProviderId,
            id: TileId,
        ) -> bool {
            self.CheckRasterProvider(provider);
            let tile = Self::FindTilingIn(
                [
                    self.active.as_deref(),
                    self.pending.as_deref(),
                    self.recycle.as_deref(),
                ],
                &self.tiling_locations,
                id.tiling,
            )
            .TileById(id);
            self.raster_provider
                .as_deref()
                .unwrap()
                .0
                .IsResourceReadyToDraw(tile.draw_info().GetResource())
        }
        fn SetReadyToDrawCallbackForTiles(
            &mut self,
            provider: RasterBufferProviderId,
            _resources: &[TileId],
            _callback: OnceClosure,
            _previous: u64,
        ) -> u64 {
            self.CheckRasterProvider(provider);
            // Source: cc/raster/zero_copy_raster_buffer_provider.cc:203-209.
            // CPU playback publishes before task completion, so no delayed
            // GPU readiness callback exists. This is the native CPU branch.
            0
        }
        fn BuildRasterQueue(
            &mut self,
            client: TileManagerClientId,
            priority: TreePriority,
            kind: Type,
        ) -> Box<dyn RasterTilePriorityQueue> {
            self.CheckClient(client);
            self.WithQueries(|queries| {
                <dyn RasterTilePriorityQueue>::Create(
                    HostPictureQueueLayers::new(queries.active.as_ref()),
                    HostPictureQueueLayers::new(queries.pending.as_ref()),
                    priority,
                    kind,
                    queries,
                )
            })
        }
        fn BuildEvictionQueue(
            &mut self,
            client: TileManagerClientId,
        ) -> Box<EvictionTilePriorityQueue> {
            self.CheckClient(client);
            self.WithQueries(|queries| {
                let mut queue = Box::new(EvictionTilePriorityQueue::new());
                queue.Build(
                    HostPictureQueueLayers::new(queries.active.as_ref()),
                    HostPictureQueueLayers::new(queries.pending.as_ref()),
                    queries,
                );
                queue
            })
        }
        fn NotifyReadyToActivate(&mut self, client: TileManagerClientId) {
            self.CheckClient(client);
            NotifyReadyToActivateForLiveParts(
                *self.pending_fully_painted,
                self.delegate,
                self.services,
            )
        }
        fn NotifyReadyToDraw(&mut self, client: TileManagerClientId) {
            self.CheckClient(client);
            NotifyReadyToDrawForLiveParts(self.likely_draw, self.delegate, self.services)
        }
        fn NotifyAllTileTasksCompleted(&mut self, client: TileManagerClientId) {
            self.CheckClient(client);
            NotifyAllTileTasksCompletedForLiveParts(
                self.settings,
                self.global,
                self.image_cache,
                *self.sink,
                self.compositor_visibility,
                self.worker_visibility,
                self.services,
            )
        }
        fn HasPendingTree(&mut self, client: TileManagerClientId) -> bool {
            self.CheckClient(client);
            self.pending.is_some()
        }
        fn SetNeedsRedraw(
            &mut self,
            client: TileManagerClientId,
            animation_only: bool,
            skip: bool,
        ) {
            self.CheckClient(client);
            let promises = RequestRedrawForHost(
                self.settings,
                self.delegate,
                self.monitors,
                self.events,
                animation_only,
                skip,
                &mut HostImplContext {
                    services: self.services,
                },
            );
            QueuePinnedLatencyPromisesOnActiveTree(
                self.active.as_deref_mut().expect("source active tree"),
                promises,
            );
        }
        fn SetIsLikelyToRequireADraw(&mut self, client: TileManagerClientId, value: bool) {
            self.CheckClient(client);
            *self.likely_draw = value;
        }
        fn RequestImplSideInvalidationForCheckerImagedTiles(
            &mut self,
            client: TileManagerClientId,
        ) {
            self.CheckClient(client);
            self.services
                .SetNeedsImplSideInvalidation(self.delegate, false);
        }
        fn WithTilesWithResourceIterator<Output>(
            &mut self,
            client: TileManagerClientId,
            pool_id: ResourcePoolId,
            body: impl for<'s> FnOnce(ResourceIterationParts<'s>) -> Output,
        ) -> Output {
            self.CheckClient(client);
            let mut body = Some(body);
            let mut result = None;
            let pool = self.pool.as_deref_mut().expect("source initialized pool");
            assert_eq!(pool.identity(), pool_id);
            let active = self.active.as_deref_mut().expect("source active tree");
            let mut pending = self.pending.as_deref_mut();
            let recycle = self.recycle.as_deref();
            let input = self.input.as_ref().map(InputHandlerView::reborrow);
            let mut latency_promises = Vec::new();
            self.services.WithPictureExternalParts(
                &mut |environment, _picture, _tile, _mutation, _registration, release| {
                    let read = TileReadFields {
                        settings: self.settings,
                        debug: self.debug,
                        caps: self.caps,
                        global: self.global,
                        high_res: self.high_res,
                        viewport_priority: self.viewport_priority,
                        external_viewport: self.external_viewport,
                        sink: self.sink,
                        frame_tracker: self.frame_tracker,
                        input: input.as_ref().map(InputHandlerView::reborrow),
                        delegate: self.delegate,
                        environment,
                        family: PhantomData,
                    };
                    let traversal = ResourceTraversal {
                        active,
                        pending: pending.as_deref_mut(),
                        recycle,
                        read,
                        notification: HostPictureNotificationParts {
                            settings: self.settings,
                            delegate: self.delegate,
                            monitors: self.monitors,
                            events: self.events,
                            provider: self.provider,
                            layer_context: self.layer_context,
                            sink: self.sink,
                            latency_promises: &mut latency_promises,
                            services: release,
                        },
                    };
                    result = Some(body
                        .take()
                        .expect("source external field split executes once")(
                        ResourceIterationParts {
                            traversal: Box::new(traversal),
                            pool,
                        },
                    ));
                },
            );
            QueuePinnedLatencyPromisesOnActiveTree(
                self.active.as_deref_mut().expect("source active tree"),
                latency_promises,
            );
            result.expect("source external field split executes synchronously")
        }
    }

    fn NotifyOnTree(
        tree: &mut LayerTreeImpl,
        active_id: LayerTreeId,
        id: TileId,
        layer_id: i32,
        external: Option<&Tile>,
        damage: bool,
        redraw: bool,
        environment: &dyn HostPictureReadEnvironment,
        host: &mut HostPictureNotificationParts<'_>,
    ) {
        use crate::cc::trees::layer_tree_impl::services::LayerTreeLayerStorage;
        let (layers, fields) = tree.SplitLayerTreeFields();
        layers.WithStorageAndTracking(|storage, tracking| {
            let Some(layer) = storage.LayerByIdMut(layer_id) else {
                return;
            };
            let Some(picture) = layer.AsPictureLayerMut() else {
                return;
            };
            let mut push = ResourcePush {
                id: fields.id,
                active: active_id,
                settings: host.settings,
                environment,
                should_push: tracking.should_push_properties,
                needs_update: fields.needs_update_draw_properties,
                family: PhantomData,
            };
            let mut parts = picture.TileNotificationParts();
            if let Some(tile) = external {
                parts.WithTileTilingState(id.tiling, |state, parts| {
                    let mut notification = CurrentFullPictureNotification {
                        parts,
                        push: &mut push,
                    };
                    host.NotifyCurrent(state, Some(&mut notification), tile, damage, redraw)
                });
            } else {
                parts.WithResidentTile(id, |tile, state, parts| {
                    let mut notification = CurrentFullPictureNotification {
                        parts,
                        push: &mut push,
                    };
                    host.NotifyCurrent(state, Some(&mut notification), tile, damage, redraw)
                });
            }
        });
    }
    impl Runtime<'_> {
        fn NotifyTileStateChanged(
            &mut self,
            client: TileManagerClientId,
            tile: &Tile,
            damage: bool,
            redraw: bool,
        ) {
            self.CheckClient(client);
            self.NotifyTile(tile.identity(), tile.layer_id(), Some(tile), damage, redraw)
        }
        fn NotifyTileStateChangedById(
            &mut self,
            client: TileManagerClientId,
            id: TileId,
            damage: bool,
            redraw: bool,
        ) {
            self.CheckClient(client);
            let tile = Self::FindTilingIn(
                [
                    self.active.as_deref(),
                    self.pending.as_deref(),
                    self.recycle.as_deref(),
                ],
                &self.tiling_locations,
                id.tiling,
            )
            .TileById(id);
            self.NotifyTile(id, tile.layer_id(), None, damage, redraw)
        }
        fn NotifyTile(
            &mut self,
            id: TileId,
            layer_id: i32,
            external: Option<&Tile>,
            damage: bool,
            redraw: bool,
        ) {
            // Source: cc/trees/layer_tree_host_impl.cc:2068-2080. The source's
            // non-owning tiling pointer is resolved through its actual pending
            // or active Picture, and detached tilings retain source early exit.
            let tree_for_id = |tree: Option<&LayerTreeImpl>| {
                tree.and_then(|tree| tree.LayerById(layer_id))
                    .and_then(|layer| layer.AsPictureLayer())
                    .and_then(|picture| {
                        picture
                            .picture_layer_tiling_set()
                            .TilingByIdIfPresent(id.tiling)
                    })
                    .map(|tiling| tiling.tree())
            };
            let Some(role) = tree_for_id(self.pending.as_deref())
                .or_else(|| tree_for_id(self.active.as_deref()))
            else {
                return;
            };
            let active_id = self.active.as_ref().expect("source active tree").id;
            let tree = if role == WhichTree::PENDING_TREE {
                self.pending.as_deref_mut().unwrap()
            } else {
                self.active.as_deref_mut().unwrap()
            };
            let mut latency_promises = Vec::new();
            self.services.WithPictureExternalParts(
                &mut |environment, _picture, _tiles, _mutation, _registration, release| {
                    let mut host = HostPictureNotificationParts {
                        settings: self.settings,
                        delegate: self.delegate,
                        monitors: self.monitors,
                        events: self.events,
                        provider: self.provider,
                        layer_context: self.layer_context,
                        sink: self.sink,
                        latency_promises: &mut latency_promises,
                        services: release,
                    };
                    NotifyOnTree(
                        tree,
                        active_id,
                        id,
                        layer_id,
                        external,
                        damage,
                        redraw,
                        environment,
                        &mut host,
                    );
                },
            );
            QueuePinnedLatencyPromisesOnActiveTree(
                self.active.as_deref_mut().expect("source active tree"),
                latency_promises,
            );
        }
    }

    impl TileManagerRuntime for Runtime<'_> {
        fn UnregisterDumpProvider(&mut self, owner: TileManagerId) {
            Runtime::UnregisterDumpProvider(self, owner)
        }
        fn OnceCommand(
            &self,
            owner: TileManagerId,
            lifetime: Weak<()>,
            command: TileManagerCommand,
        ) -> compositor_values::task_runner::OnceClosure {
            Runtime::OnceCommand(self, owner, lifetime, command)
        }
        fn CheckRasterFinishedQueries(&mut self, id: RasterQueryQueueId) -> bool {
            Runtime::CheckRasterFinishedQueries(self, id)
        }
        fn IsResourceReadyToDrawForTile(
            &mut self,
            provider: RasterBufferProviderId,
            tile: TileId,
        ) -> bool {
            Runtime::IsResourceReadyToDrawForTile(self, provider, tile)
        }
        fn SetReadyToDrawCallbackForTiles(
            &mut self,
            provider: RasterBufferProviderId,
            resources: &[TileId],
            callback: compositor_values::task_runner::OnceClosure,
            previous_callback_id: u64,
        ) -> u64 {
            Runtime::SetReadyToDrawCallbackForTiles(
                self,
                provider,
                resources,
                callback,
                previous_callback_id,
            )
        }
        fn TaskManagerServices(
            &self,
        ) -> Arc<dyn compositor_raster::raster_task::TileTaskManagerServices> {
            Runtime::TaskManagerServices(self)
        }
        fn DestroyCheckerImageTracker(&mut self, id: CheckerImageTrackerId) {
            Runtime::DestroyCheckerImageTracker(self, id)
        }
        fn DestroyDecodedImageTracker(&mut self, id: DecodedImageTrackerId) {
            Runtime::DestroyDecodedImageTracker(self, id)
        }
        fn DestroyImageController(&mut self, id: ImageControllerId) {
            Runtime::DestroyImageController(self, id)
        }
        fn ImagePartitionParts(
            &mut self,
            source_tiling: compositor_tile::tile_types::PictureLayerTilingId,
            tile: TileId,
            enclosing_rect: Rect,
            client: TileManagerClientId,
            checker: CheckerImageTrackerId,
        ) -> ImagePartitionParts<'_> {
            Runtime::ImagePartitionParts(
                self,
                source_tiling,
                tile,
                enclosing_rect,
                client,
                checker,
            )
        }
        fn WithTilesWithResourceIterator<Output>(
            &mut self,
            client: TileManagerClientId,
            pool: ResourcePoolId,
            body: impl for<'s> FnOnce(ResourceIterationParts<'s>) -> Output,
        ) -> Output {
            Runtime::WithTilesWithResourceIterator(self, client, pool, body)
        }
        fn GetTargetColorParams(
            &self,
            client: TileManagerClientId,
            usage: crate::cc::trees::layer_tree_host_impl::services::ContentColorUsage,
        ) -> crate::cc::trees::layer_tree_host_impl::services::HostTargetColorParams::<crate::runtime::resources::RasterColorSpace> {
            Runtime::GetTargetColorParams(self, client, usage)
        }
        fn GetTileFormat(
            &self,
            client: TileManagerClientId,
        ) -> compositor_resource::resource_types::SharedImageFormat {
            Runtime::GetTileFormat(self, client)
        }
        fn GraphTrace(&self) -> &dyn crate::cc::tiles::tile_manager::TileManagerGraphTrace {
            Runtime::GraphTrace(self)
        }
        fn ShouldRecordSubsampledMetric(&self, sampling_rate: f32) -> bool {
            Runtime::ShouldRecordSubsampledMetric(self, sampling_rate)
        }
        fn TraceBeginDefault(&self, event: &'static str) {
            Runtime::TraceBeginDefault(self, event)
        }
        fn TraceEndWithState(
            &self,
            state: impl FnOnce() -> layerize_commit::property_types::TracedValueJSON,
        ) {
            Runtime::TraceEndWithState(self, state)
        }
        fn LogError(&self, message: &'static str) {
            Runtime::LogError(self, message)
        }
        fn HistogramBoolean(&self, name: &'static str, value: bool) {
            Runtime::HistogramBoolean(self, name, value)
        }
        fn HistogramMemoryMB(&self, name: &'static str, value: i64) {
            Runtime::HistogramMemoryMB(self, name, value)
        }
        fn TraceBeginOnTrack(&self, event: &'static str, track: TileManagerTraceTrack) {
            Runtime::TraceBeginOnTrack(self, event, track)
        }
        fn TraceEndOnTrack(&self, track: TileManagerTraceTrack) {
            Runtime::TraceEndOnTrack(self, track)
        }
        fn TraceInstantOnTrack(
            &self,
            event: &'static str,
            track: TileManagerTraceTrack,
            state: impl FnOnce() -> Option<layerize_commit::property_types::TracedValueJSON>,
        ) {
            Runtime::TraceInstantOnTrack(self, event, track, state)
        }
        fn TestSharedImageInterface(
            &self,
        ) -> &dyn compositor_resource::resource_pool_boundary::PoolSharedImageInterface {
            Runtime::TestSharedImageInterface(self)
        }
        fn TraceScopeWithArgs(
            &self,
            event: &'static str,
            arguments: impl FnOnce() -> Vec<TileManagerTraceArgument>,
        ) -> Box<dyn TileManagerTraceScope> {
            Runtime::TraceScopeWithArgs(self, event, arguments)
        }
        fn AllTilesDoneCommand(
            &self,
            owner: TileManagerId,
            lifetime: Weak<()>,
            start_time: TimeTicks,
        ) -> Box<dyn FnOnce(bool) + Send> {
            Runtime::AllTilesDoneCommand(self, owner, lifetime, start_time)
        }
        fn RasterQueryCapability(
            &self,
            id: RasterQueryQueueId,
        ) -> Arc<dyn crate::cc::tiles::tile_manager::TileManagerRasterQueryQueue> {
            Runtime::RasterQueryCapability(self, id)
        }
        fn RasterFlushCapability(
            &self,
            id: RasterBufferProviderId,
        ) -> Arc<dyn crate::cc::tiles::tile_manager::TileManagerRasterFlush> {
            Runtime::RasterFlushCapability(self, id)
        }
        fn FeatureEnabled(&self, feature: TileManagerFeature) -> bool {
            Runtime::FeatureEnabled(self, feature)
        }
        fn ReclaimDelayInSeconds(&self) -> i64 {
            Runtime::ReclaimDelayInSeconds(self)
        }
        fn Now(&self) -> TimeTicks {
            Runtime::Now(self)
        }
        fn NowWithClock(&self, clock: PoolClockId) -> TimeTicks {
            Runtime::NowWithClock(self, clock)
        }
        fn RasterBufferProvider(
            &mut self,
            id: RasterBufferProviderId,
        ) -> &mut dyn RasterBufferProvider {
            Runtime::RasterBufferProvider(self, id)
        }
        fn AcquireRasterBufferForResource(
            &mut self,
            provider: RasterBufferProviderId,
            pool: ResourcePoolId,
            resource: &InUsePoolResource,
            resource_content_id: u64,
            previous_content_id: u64,
        ) -> Option<compositor_tile::tile_types::RasterBuffer> {
            Runtime::AcquireRasterBufferForResource(
                self,
                provider,
                pool,
                resource,
                resource_content_id,
                previous_content_id,
            )
        }
        fn TileRasterSourceAndPool(
        &mut self,
        tile: TileId,
        source_tiling: compositor_tile::tile_types::PictureLayerTilingId,
        pool: ResourcePoolId,
        ) -> (&Tile, &crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion>, &mut ResourcePool){
            Runtime::TileRasterSourceAndPool(self, tile, source_tiling, pool)
        }
        fn GetMSAASampleCountForRaster(
            &self,
            client: TileManagerClientId,
            display_list: &<crate::runtime::paint::RasterSourceStorage<crate::runtime::skia::SkRegion> as TileManagerRasterSource>::DisplayItemList,
        ) -> i32 {
            Runtime::GetMSAASampleCountForRaster(self, client, display_list)
        }
        fn CreatePlaybackImageProvider(
            &mut self,
            cache: Option<ImageDecodeCacheId>,
            target: &crate::cc::trees::layer_tree_host_impl::services::HostTargetColorParams<crate::runtime::resources::RasterColorSpace>,
            settings: PlaybackImageProviderSettings,
        ) -> crate::runtime::paint::CpuPlaybackImageProvider<SkRegion> {
            Runtime::CreatePlaybackImageProvider(self, cache, target, settings)
        }
        fn CreatePaintWorkletImageProvider(
            &mut self,
            records: compositor_layers::cc::layers::picture_layer_impl::context::PaintWorkletRecordMap<crate::runtime::paint::CpuWorkletInput, crate::runtime::paint::CpuPaintRecord<crate::runtime::skia::SkRegion>>,
        ) -> crate::runtime::paint::CpuWorkletProvider<SkRegion> {
            Runtime::CreatePaintWorkletImageProvider(self, records)
        }
        fn TileAndPool(
            &mut self,
            tile: TileId,
            pool: ResourcePoolId,
        ) -> (&mut Tile, &mut ResourcePool) {
            Runtime::TileAndPool(self, tile, pool)
        }
        fn NotifyTileStateChanged(
            &mut self,
            client: TileManagerClientId,
            tile: &Tile,
            update_damage: bool,
            set_needs_redraw: bool,
        ) {
            Runtime::NotifyTileStateChanged(
                self,
                client,
                tile,
                update_damage,
                set_needs_redraw,
            )
        }
        fn NotifyTileStateChangedById(
            &mut self,
            client: TileManagerClientId,
            tile: TileId,
            update_damage: bool,
            set_needs_redraw: bool,
        ) {
            Runtime::NotifyTileStateChangedById(
                self,
                client,
                tile,
                update_damage,
                set_needs_redraw,
            )
        }
        fn NotifyReadyToActivate(&mut self, client: TileManagerClientId) {
            Runtime::NotifyReadyToActivate(self, client)
        }
        fn NotifyReadyToDraw(&mut self, client: TileManagerClientId) {
            Runtime::NotifyReadyToDraw(self, client)
        }
        fn NotifyAllTileTasksCompleted(&mut self, client: TileManagerClientId) {
            Runtime::NotifyAllTileTasksCompleted(self, client)
        }
        fn HasPendingTree(&mut self, client: TileManagerClientId) -> bool {
            Runtime::HasPendingTree(self, client)
        }
        fn SetNeedsRedraw(
            &mut self,
            client: TileManagerClientId,
            animation_only: bool,
            skip_if_inside_draw: bool,
        ) {
            Runtime::SetNeedsRedraw(self, client, animation_only, skip_if_inside_draw)
        }
        fn SetIsLikelyToRequireADraw(&mut self, client: TileManagerClientId, value: bool) {
            Runtime::SetIsLikelyToRequireADraw(self, client, value)
        }
        fn RequestImplSideInvalidationForCheckerImagedTiles(
            &mut self,
            client: TileManagerClientId,
        ) {
            Runtime::RequestImplSideInvalidationForCheckerImagedTiles(self, client)
        }
        fn ResourcePool(&self, id: ResourcePoolId) -> &ResourcePool {
            Runtime::ResourcePool(self, id)
        }
        fn ResourcePoolMutable(&mut self, id: ResourcePoolId) -> &mut ResourcePool {
            Runtime::ResourcePoolMutable(self, id)
        }
        fn TileByIdMutable(&mut self, id: TileId) -> &mut Tile {
            Runtime::TileByIdMutable(self, id)
        }
        fn BuildRasterQueue(
            &mut self,
            client: TileManagerClientId,
            tree_priority: TreePriority,
            kind: Type,
        ) -> Box<dyn RasterTilePriorityQueue> {
            Runtime::BuildRasterQueue(self, client, tree_priority, kind)
        }
        fn BuildEvictionQueue(
            &mut self,
            client: TileManagerClientId,
        ) -> Box<EvictionTilePriorityQueue> {
            Runtime::BuildEvictionQueue(self, client)
        }
        fn TraceScope(&self, event: &'static str) -> Box<dyn TileManagerTraceScope> {
            Runtime::TraceScope(self, event)
        }
        fn TraceInstant(
            &self,
            event: &'static str,
            state: impl FnOnce() -> Option<layerize_commit::property_types::TracedValueJSON>,
        ) {
            Runtime::TraceInstant(self, event, state)
        }
        fn HistogramDuration(
            &self,
            name: &'static str,
            value: TimeDelta,
            min: TimeDelta,
            max: TimeDelta,
            buckets: usize,
        ) {
            Runtime::HistogramDuration(self, name, value, min, max, buckets)
        }
    }

    impl TileManagerImages for Runtime<'_> {
        fn ImageController(&mut self, id: ImageControllerId) -> &mut dyn ImageController {
            Runtime::ImageController(self, id)
        }
        fn DecodedImageTracker(
            &mut self,
            id: DecodedImageTrackerId,
        ) -> &mut dyn DecodedImageTracker {
            Runtime::DecodedImageTracker(self, id)
        }
        fn CheckerImageTracker(
            &mut self,
            id: CheckerImageTrackerId,
        ) -> &mut dyn CheckerImageTracker {
            Runtime::CheckerImageTracker(self, id)
        }
    }
