//! Surface registration, queue admission, activation and resource return.
//! See components/viz/service/surfaces/surface.cc:252-283,476-492.
use crate::{
    manager::SurfaceManager,
    surface::{QueueFrameResult, Surface},
};
use base_containers::{FlatMap, FlatSet};
use display_damage::{DisplayDamageEngine, IDisplayDamageEngine};
use gfx::geometry::Rect;
use surface_data::{
    CoreIdFromRuntime, CoreRangeFromRuntime, CoreSurfaceId, FrameData, FrameSubmission,
    SurfaceInfo, SurfaceRange, SurfaceSource, VizError,
};
use viz_common::{
    draw_quad::{QuadMaterial, RenderPassId},
    returned_resource::RasterReturnedResource,
    CompositorFrame,
};

// Kept: Surface submission and lifetime embedder service, impl in surface_store.
pub trait ISurfaceEngine: SurfaceSource {
    fn SubmitFrame(
        &mut self,
        id: CoreSurfaceId,
        frame: CompositorFrame,
    ) -> Result<FrameSubmission, VizError>;
    fn SetRootSurface(&mut self, id: CoreSurfaceId);
    fn MarkAsDrawn(&mut self, id: CoreSurfaceId);
    fn DestroySurface(&mut self, id: CoreSurfaceId) -> Option<Vec<RasterReturnedResource>>;
}

pub struct SurfaceEngine {
    manager: SurfaceManager,
    damage: Box<dyn IDisplayDamageEngine>,
    frame_indices: FlatMap<CoreSurfaceId, u32>,
    next_submission: u64,
}

impl Default for SurfaceEngine {
    fn default() -> Self {
        Self::new(Box::new(DisplayDamageEngine::default()))
    }
}

impl SurfaceEngine {
    pub fn new(damage: Box<dyn IDisplayDamageEngine>) -> Self {
        Self {
            manager: SurfaceManager::new(),
            damage,
            frame_indices: FlatMap::new(),
            next_submission: 0,
        }
    }
}

impl SurfaceSource for SurfaceEngine {
    fn ActiveFrame(&self, id: CoreSurfaceId) -> Option<&FrameData> {
        self.manager.GetSurfaceForId(id)?.active_frame()
    }

    fn ActiveReferences(&self, id: CoreSurfaceId) -> &[CoreSurfaceId] {
        self.manager.GetSurfaceForId(id).map_or(&[], |surface| {
            surface.active_referenced_surfaces().iter().as_slice()
        })
    }

    fn LatestInFlight(&self, range: &SurfaceRange) -> Option<CoreSurfaceId> {
        self.manager
            .GetLatestInFlightSurface(range)
            .map(Surface::surface_id)
    }

    fn Damage(&self, id: CoreSurfaceId, pass: RenderPassId, fallback: Rect) -> Rect {
        self.damage.Damage(id, pass, fallback)
    }

    fn IsDamageContinuous(&self, id: CoreSurfaceId) -> bool {
        self.damage.IsDamageContinuous(id)
    }
}

impl ISurfaceEngine for SurfaceEngine {
    fn SubmitFrame(
        &mut self,
        core: CoreSurfaceId,
        frame: CompositorFrame,
    ) -> Result<FrameSubmission, VizError> {
        if self.manager.GetSurfaceForId(core).is_none() {
            let root = frame
                .render_pass_list
                .last()
                .ok_or(VizError::MissingRenderPass)?;
            let size =
                gfx::geometry::Size::new(root.output_rect.width(), root.output_rect.height());
            let info = SurfaceInfo::new(
                core,
                frame.metadata.device_scale_factor.max(f32::MIN_POSITIVE),
                size,
            );
            self.manager.CreateSurface(info, 0).map_err(|error| {
                eprintln!(
                    "viz-surface-error operation=create core_id={} error={error}",
                    core
                );
                VizError::InvalidSurface
            })?;
            if self.manager.GetRootSurfaceId().is_none() {
                self.manager.SetRootSurfaceId(core);
                self.damage.SetNewRootSurface(core);
            }
        }
        // Do not replace a pending frame's dependency registrations when
        // the new frame cannot be queued (surface.cc:252-283).
        if !self
            .manager
            .GetSurfaceForId(core)
            .is_some_and(|surface| surface.CanQueueFrame(&frame))
        {
            return Err(VizError::InvalidSurface);
        }
        self.next_submission = self.next_submission.wrapping_add(1).max(1);
        let submission = self.next_submission;
        let counter = self.frame_indices.get_or_insert_with(core, || 0);
        *counter = counter.wrapping_add(1).max(1);
        let frame_index = *counter;
        let activation_dependencies = frame
            .metadata
            .activation_dependencies
            .iter()
            .map(CoreIdFromRuntime)
            .collect::<FlatSet<_>>();
        let activation_dependencies = if frame.metadata.is_handling_interaction
            || (frame.metadata.deadline.deadline_in_frames == 0
                && !frame.metadata.deadline.use_default_lower_bound_deadline)
        {
            self.manager
                .PrepareActivationDependencies(core, std::iter::empty())
        } else {
            self.manager
                .PrepareActivationDependencies(core, activation_dependencies)
        };
        let damage_state = {
            let previous = self
                .manager
                .GetSurfaceForId(core)
                .and_then(Surface::active_frame)
                .map(|f| &f.frame);
            self.damage.UpdateFrame(core, &frame, previous)
        };
        let mut referenced_surfaces: Vec<_> = frame
            .metadata
            .referenced_surfaces
            .iter()
            .map(CoreRangeFromRuntime)
            .collect();
        // A direct producer can submit a SurfaceDrawQuad without passing
        // through LayerTreeHostImpl's metadata collector. The Surface graph
        // still follows every resident quad range.
        for range in frame.render_pass_list.iter().flat_map(|pass| {
            pass.quad_list
                .iter()
                .filter_map(|quad| match &quad.material {
                    QuadMaterial::Surface { surface_range, .. } => {
                        Some(CoreRangeFromRuntime(surface_range))
                    }
                    _ => None,
                })
        }) {
            if !referenced_surfaces.contains(&range) {
                referenced_surfaces.push(range);
            }
        }
        let data = FrameData {
            frame,
            frame_index,
            submission,
            producer_token: damage_state.producer_token,
            damage_start_token: damage_state.damage_start_token,
            damage_continuous: damage_state.continuous,
            pending_damage: damage_state.pass_damage,
            activation_dependencies,
            referenced_surfaces,
            acknowledged: false,
            frame_drawn: false,
            will_be_notified_of_presentation: false,
        };
        let result = self
            .manager
            .GetSurfaceForIdMutable(core)
            .expect("surface created")
            .QueueFrame(data);
        if result == QueueFrameResult::REJECTED {
            let info = self
                .manager
                .GetSurfaceForId(core)
                .map(|surface| surface.surface_info().ToString())
                .unwrap_or_else(|| "missing".into());
            eprintln!(
                "viz-surface-error operation=queue core_id={} surface={info}",
                core
            );
            return Err(VizError::InvalidSurface);
        }
        if result == QueueFrameResult::ACCEPTED_ACTIVE {
            self.manager.SurfaceActivated(core);
        }
        let returned_resources = self
            .manager
            .GetSurfaceForIdMutable(core)
            .expect("surface created")
            .TakeReturnedResources();
        Ok(FrameSubmission {
            submission,
            returned_resources,
        })
    }

    fn SetRootSurface(&mut self, core: CoreSurfaceId) {
        if self.manager.GetRootSurfaceId() != Some(core) {
            self.manager.SetRootSurfaceId(core);
            self.damage.SetNewRootSurface(core);
            self.damage.SetRootFrameMissing(
                self.manager
                    .GetSurfaceForId(core)
                    .and_then(|surface| surface.active_frame())
                    .is_none(),
            );
        }
    }

    fn MarkAsDrawn(&mut self, core: CoreSurfaceId) {
        self.damage.DidFinishFrame(core);
        if let Some(surface) = self.manager.GetSurfaceForIdMutable(core) {
            surface.MarkAsDrawn();
        }
    }

    fn DestroySurface(&mut self, core: CoreSurfaceId) -> Option<Vec<RasterReturnedResource>> {
        self.frame_indices.remove(&core);
        self.damage.OnSurfaceMarkedForDestruction(core);
        let mut surface = self.manager.DestroySurface(core)?;
        surface.Close();
        Some(surface.TakeReturnedResources())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use surface_data::{CoreId, RuntimeIdFromCore, SurfaceId};
    use viz_common::{surfaces::SurfaceRange, CompositorRenderPass};

    #[test]
    fn retiring_embedded_surfaces_releases_active_and_pending_registrations() {
        let mut engine = SurfaceEngine::default();
        let [parent, child, next] = [1, 2, 3].map(|id| CoreId(SurfaceId(id)));
        let frame = |token, child: Option<CoreSurfaceId>| {
            let mut frame = CompositorFrame::default();
            frame.metadata.frame_token = token;
            frame.metadata.device_scale_factor = 1.0;
            let mut pass = CompositorRenderPass::default();
            pass.id = RenderPassId(1);
            pass.output_rect = Rect::FromXYWH(0, 0, 10, 10);
            frame.render_pass_list.push(Box::new(pass));
            if let Some(id) = child {
                frame.metadata.referenced_surfaces.push(SurfaceRange {
                    start: None,
                    end: RuntimeIdFromCore(id),
                });
            }
            frame
        };
        for order in [[parent, child], [child, parent]] {
            engine.SubmitFrame(child, frame(1, None)).unwrap();
            engine.SubmitFrame(parent, frame(1, Some(child))).unwrap();
            engine.SetRootSurface(parent);
            let mut pending = frame(2, Some(next));
            pending.metadata.deadline.deadline_in_frames = 1;
            pending
                .metadata
                .activation_dependencies
                .push(RuntimeIdFromCore(next));
            engine.SubmitFrame(parent, pending).unwrap();
            assert!(engine.manager.HasBlockedEmbedder(next.frame_sink_id()));
            for id in order {
                engine.DestroySurface(id).unwrap();
            }
            for id in [parent, child, next] {
                assert!(engine.manager.GetAllocationGroupForSurfaceId(id).is_none());
                assert!(engine.manager.GetSurfaceReferencedTimestamp(id).is_none());
            }
        }
    }
}
