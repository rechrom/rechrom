//! A manager keeps the same image owners across frame sink replacements.
use super::*;
use crate::{
    image_decode_cache::ImageDecodeResult,
    tile_manager_services::{CheckerImageTracker, DecodedImageTracker, ImageController},
    tile_types::DrawImage,
};

// Kept: cc::CheckerImageTrackerClient (cc/tiles/checker_image_tracker.h).
pub trait CheckerImageClient: Send + Sync {
    fn NeedsInvalidationForCheckerImagedTiles(&self);
}

/// Borrowed while attaching a manager. Trackers retain only the endpoints they use.
pub struct ImageControllerInit<'a> {
    pub owner: TileManagerId,
    pub origin: &'a Arc<dyn SequencedTaskRunner>,
    pub worker: &'a Arc<dyn SequencedTaskRunner>,
    pub client: &'a Arc<dyn CheckerImageClient>,
    pub enable_checker_imaging: bool,
    pub min_image_bytes_to_checker: usize,
}

// Kept: cc::TileManager::TileManager (cc/tiles/tile_manager.cc:368-413).
pub trait IImageControllerEngine {
    fn CreateImages(&self, init: ImageControllerInit<'_>) -> ImageTracking;
}

/// Field order releases tracker locks before dropping the controller.
pub struct ImageTracking {
    pub checker: Box<dyn CheckerImageTracker + Send>,
    pub decoded: Box<dyn DecodedImageTracker + Send>,
    pub controller: Box<dyn ImageController + Send>,
}

// Kept: cc::ImageController (cc/tiles/image_controller.h).
/// Only this request endpoint can outlive the manager in a decode callback.
pub trait IImageDecodeRequests: Send + Sync {
    fn MaximumMemoryLimitBytes(&self) -> usize;
    fn QueueImageDecode(
        &self,
        image: DrawImage,
        speculative: bool,
        completion: Box<dyn FnOnce(u64, ImageDecodeResult) + Send>,
    ) -> u64;
    fn UnlockImageDecode(&self, request: u64);
}

// Kept: cc::DecodedImageTracker (cc/tiles/decoded_image_tracker.h).
pub trait IDecodedImageTrackerEngine {
    fn CreateTracker(
        &self,
        controller: Arc<dyn IImageDecodeRequests>,
        origin: &Arc<dyn SequencedTaskRunner>,
    ) -> Box<dyn DecodedImageTracker + Send>;
}

// Kept: cc::CheckerImageTracker (cc/tiles/checker_image_tracker.h).
pub trait ICheckerImageTrackerEngine {
    fn CreateTracker(
        &self,
        controller: Arc<dyn IImageDecodeRequests>,
        client: &Arc<dyn CheckerImageClient>,
        enable_checker_imaging: bool,
        min_image_bytes_to_checker: usize,
    ) -> Box<dyn CheckerImageTracker + Send>;
}

/// Copying the binding never clones tracker state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TileImages(TileManagerId);

impl TileImages {
    pub fn new(owner: TileManagerId) -> Self {
        Self(owner)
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
            .Images(*self).checker
            .TakeImagesToInvalidateOnSyncTree()
    }
    // Source: cc/tiles/tile_manager.h:148
    // Source: cc/tiles/tile_manager.cc:2073-2075
    pub fn DidActivateSyncTree(
        &self,
        context: &mut impl crate::tile_manager_services::TileManagerImages,
    ) {
        context
            .Images(*self).checker
            .DidActivateSyncTree();
    }
    // Source: cc/tiles/tile_manager.h:149
    // Source: cc/tiles/tile_manager.cc:2077-2080
    pub fn ClearCheckerImageTracking(
        checker: TileImages,
        can_clear_decode_policy_tracking: bool,
        context: &mut impl crate::tile_manager_services::TileManagerImages,
    ) {
        context
            .Images(checker).checker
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
            .Images(*self).checker
            .set_force_disabled(force_disable);
    }
    // Source: cc/tiles/tile_manager.h:205
    // Source: cc/tiles/tile_manager.cc:1781-1783
    pub fn FlushImageControllerTasksForTesting(
        &self,
        context: &mut impl crate::tile_manager_services::TileManagerImages,
    ) {
        context
            .Images(*self).controller
            .FlushDecodeTasksForTesting();
    }
    // Source: cc/tiles/tile_manager.h:226-228
    pub fn checker_image_tracker<'c, C: crate::tile_manager_services::TileManagerImages>(
        &self,
        context: &'c mut C,
    ) -> &'c mut dyn crate::tile_manager_services::CheckerImageTracker {
        &mut *context.Images(*self).checker
    }
    // Source: cc/tiles/tile_manager.h:229-231
    pub fn decoded_image_tracker<'c, C: crate::tile_manager_services::TileManagerImages>(
        &self,
        context: &'c mut C,
    ) -> &'c mut dyn crate::tile_manager_services::DecodedImageTracker {
        &mut *context.Images(*self).decoded
    }
}
