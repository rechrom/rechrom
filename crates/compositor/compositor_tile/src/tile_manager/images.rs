//! Per-manager image controller and tracker bindings. The execution service
//! owns the live objects. A frame sink can change without replacing these IDs.
use super::*;

pub struct TileImages {
    pub(super) image_controller_: ImageControllerId,
    pub(super) decoded_image_tracker_: DecodedImageTrackerId,
    pub(super) checker_image_tracker_: CheckerImageTrackerId,
}

impl TileImages {
    pub(super) fn new(
        identity: TileManagerId,
        origin_task_runner: &Arc<dyn SequencedTaskRunner>,
        image_worker_task_runner: Arc<dyn SequencedTaskRunner>,
        tile_manager_settings: &TileManagerSettings,
        context: &mut impl crate::tile_manager_services::TileManagerInitialization,
    ) -> Self {
        let image_controller = context.CreateImageController(
            origin_task_runner.clone(),
            image_worker_task_runner,
            identity,
        );
        let decoded_image_tracker =
            context.CreateDecodedImageTracker(image_controller, origin_task_runner.clone());
        let checker_image_tracker = context.CreateCheckerImageTracker(
            image_controller,
            identity,
            tile_manager_settings.enable_checker_imaging,
            tile_manager_settings.min_image_bytes_to_checker,
        );
        Self {
            image_controller_: image_controller,
            decoded_image_tracker_: decoded_image_tracker,
            checker_image_tracker_: checker_image_tracker,
        }
    }

    pub(super) fn Destroy(&mut self, context: &mut impl TileManagerRuntime) {
        context.DestroyCheckerImageTracker(self.checker_image_tracker_);
        context.DestroyDecodedImageTracker(self.decoded_image_tracker_);
        context.DestroyImageController(self.image_controller_);
    }
    // Source: cc/tiles/tile_manager.h:147
    // Source: cc/tiles/tile_manager.cc:2069-2071
    pub fn TakeImagesToInvalidateOnSyncTree<
        'c,
        C: crate::tile_manager_services::TileManagerImages,
    >(
        &self,
        context: &'c mut C,
    ) -> &'c std::collections::BTreeSet<crate::tile_types::PaintImageId> {
        context
            .CheckerImageTracker(self.checker_image_tracker_)
            .TakeImagesToInvalidateOnSyncTree()
    }
    // Source: cc/tiles/tile_manager.h:148
    // Source: cc/tiles/tile_manager.cc:2073-2075
    pub fn DidActivateSyncTree(
        &self,
        context: &mut impl crate::tile_manager_services::TileManagerImages,
    ) {
        context
            .CheckerImageTracker(self.checker_image_tracker_)
            .DidActivateSyncTree();
    }
    // Source: cc/tiles/tile_manager.h:149
    // Source: cc/tiles/tile_manager.cc:2077-2080
    pub fn ClearCheckerImageTracking(
        checker: CheckerImageTrackerId,
        can_clear_decode_policy_tracking: bool,
        context: &mut impl crate::tile_manager_services::TileManagerImages,
    ) {
        context
            .CheckerImageTracker(checker)
            .ClearTracker(can_clear_decode_policy_tracking);
    }
    // Source: cc/tiles/tile_manager.h:150
    // Source: cc/tiles/tile_manager.cc:2082-2084
    pub fn SetCheckerImagingForceDisabled(
        &self,
        force_disable: bool,
        context: &mut impl crate::tile_manager_services::TileManagerImages,
    ) {
        context
            .CheckerImageTracker(self.checker_image_tracker_)
            .set_force_disabled(force_disable);
    }
    // Source: cc/tiles/tile_manager.h:205
    // Source: cc/tiles/tile_manager.cc:1781-1783
    pub fn FlushImageControllerTasksForTesting(
        &self,
        context: &mut impl crate::tile_manager_services::TileManagerImages,
    ) {
        context
            .ImageController(self.image_controller_)
            .FlushDecodeTasksForTesting();
    }
    // Source: cc/tiles/tile_manager.h:226-228
    pub fn checker_image_tracker<'c, C: crate::tile_manager_services::TileManagerImages>(
        &self,
        context: &'c mut C,
    ) -> &'c mut dyn crate::tile_manager_services::CheckerImageTracker {
        context.CheckerImageTracker(self.checker_image_tracker_)
    }
    // Source: cc/tiles/tile_manager.h:229-231
    pub fn decoded_image_tracker<'c, C: crate::tile_manager_services::TileManagerImages>(
        &self,
        context: &'c mut C,
    ) -> &'c mut dyn crate::tile_manager_services::DecodedImageTracker {
        context.DecodedImageTracker(self.decoded_image_tracker_)
    }
    // Source: cc/tiles/tile_manager.h:226-228. This native external tracker
    // identity is immutable after construction and never denotes the manager.
    pub fn checker_image_tracker_id(&self) -> CheckerImageTrackerId {
        self.checker_image_tracker_
    }
}
