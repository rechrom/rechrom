// Source: components/viz/service/display/display_damage_tracker.h:1-29
// Source: components/viz/service/display/display_damage_tracker.cc:1-30
#![allow(non_snake_case)]

use base_containers::{FlatMap, FlatSet};
use gfx::geometry::Rect;
use std::time::Instant;
use surface_data::CoreSurfaceId as SurfaceId;
use viz_common::begin_frame::{BeginFrameAck, BeginFrameArgs, BeginFrameId};
use viz_common::{draw_quad::RenderPassId, CompositorFrame};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HandleInteraction {
    Yes,
    No,
    #[default]
    NoChange,
}

#[derive(Clone, Default)]
pub struct SurfaceDamageState {
    pub producer_token: u32,
    pub damage_start_token: Option<u32>,
    pub continuous: bool,
    pub pass_damage: FlatMap<RenderPassId, Rect>,
}

/// One producer's progress, independent of the surface or document key.
/// The scheduler needs only the identities of the expected and acknowledged frames.
#[derive(Clone, Copy, Debug, Default)]
pub struct SurfaceBeginFrameState {
    expected: BeginFrameId,
    acknowledged: BeginFrameId,
}

impl SurfaceBeginFrameState {
    pub fn OnBeginFrame(&mut self, id: BeginFrameId) {
        self.expected = id;
    }

    // Source: components/viz/service/display/display_damage_tracker.cc:118-132
    // A source change starts a different sequence. Source IDs have no time order.
    pub fn Acknowledge(&mut self, id: BeginFrameId) -> bool {
        if !id.IsSequenceValid() || self.acknowledged.IsNextInSequenceTo(id) {
            return false;
        }
        self.acknowledged = id;
        true
    }

    pub fn IsPending(&self, id: BeginFrameId) -> bool {
        id.IsSequenceValid() && self.expected == id && self.acknowledged != id
    }
}

/// Update against the previous active submission before queueing its successor.
// Kept: DisplayDamageTracker embedder service, impl in display_damage.
pub trait IDisplayDamageEngine {
    fn SetNewRootSurface(&mut self, id: SurfaceId);
    fn SetRootFrameMissing(&mut self, missing: bool);
    fn UpdateFrame(
        &mut self,
        id: SurfaceId,
        frame: &CompositorFrame,
        previous: Option<&CompositorFrame>,
    ) -> SurfaceDamageState;
    fn Damage(&self, id: SurfaceId, pass: RenderPassId, fallback: Rect) -> Rect;
    fn IsDamageContinuous(&self, id: SurfaceId) -> bool;
    fn DidFinishFrame(&mut self, id: SurfaceId);
    fn OnSurfaceMarkedForDestruction(&mut self, id: SurfaceId);
}

// Source: components/viz/service/display/display_damage_tracker.h:30-66
// Source: components/viz/service/display/display_damage_tracker.cc:31-88
pub struct DisplayDamageEngine {
    begin_frame_source_id_: Option<u64>,
    root_surface_id_: Option<SurfaceId>,
    root_frame_missing_: bool,
    expecting_resize_damage_: bool,
    has_surface_damage_due_to_interaction_: bool,
    earliest_input_timestamp_: Option<Instant>,
    surface_states_: FlatMap<SurfaceId, SurfaceBeginFrameState>,
    surfaces_to_ack_on_next_draw_: Vec<SurfaceId>,
    states_: FlatMap<SurfaceId, SurfaceDamageState>,
}
impl Default for DisplayDamageEngine {
    fn default() -> Self {
        Self {
            begin_frame_source_id_: None,
            root_surface_id_: None,
            root_frame_missing_: true,
            expecting_resize_damage_: false,
            has_surface_damage_due_to_interaction_: false,
            earliest_input_timestamp_: None,
            surface_states_: FlatMap::new(),
            surfaces_to_ack_on_next_draw_: Vec::new(),
            states_: FlatMap::new(),
        }
    }
}
impl DisplayDamageEngine {
    pub fn SetDisplayBeginFrameSourceId(&mut self, id: u64) {
        self.begin_frame_source_id_ = Some(id);
    }
    pub fn SetRootSurfaceDamaged(&mut self) {
        if let Some(id) = self.root_surface_id_ {
            if let Some(state) = self.states_.get_mut(&id) {
                for damage in state.pass_damage.values_mut() {
                    *damage =
                        Rect::FromBounds(i32::MIN / 4, i32::MIN / 4, i32::MAX / 4, i32::MAX / 4);
                }
            }
        }
    }
    pub fn IsRootSurfaceValid(&self) -> bool {
        self.root_surface_id_.is_some()
    }
    pub fn DisplayResized(&mut self) {
        self.expecting_resize_damage_ = true;
    }
    pub fn root_frame_missing(&self) -> bool {
        self.root_frame_missing_
    }
    pub fn expecting_root_surface_damage_because_of_resize(&self) -> bool {
        self.expecting_resize_damage_
    }
    pub fn reset_expecting_root_surface_damage_because_of_resize(&mut self) {
        self.expecting_resize_damage_ = false;
    }

    // Source: components/viz/service/display/display_damage_tracker.h:67-97
    // Source: components/viz/service/display/display_damage_tracker.cc:89-140
    pub fn ProcessSurfaceDamage(
        &mut self,
        id: SurfaceId,
        ack: BeginFrameAck,
        display_damaged: bool,
        interaction: HandleInteraction,
        earliest_input: Option<Instant>,
    ) {
        self.has_surface_damage_due_to_interaction_ |= interaction == HandleInteraction::Yes;
        if display_damaged {
            if let Some(timestamp) = earliest_input {
                self.earliest_input_timestamp_ = Some(
                    self.earliest_input_timestamp_
                        .map_or(timestamp, |old| old.min(timestamp)),
                );
            }
        }
        if Some(id) == self.root_surface_id_ {
            self.expecting_resize_damage_ = false;
        }
        if ack.frame_id.IsSequenceValid() {
            self.surface_states_
                .get_or_insert_with(id, SurfaceBeginFrameState::default)
                .Acknowledge(ack.frame_id);
        }
    }
    pub fn HasPendingSurfaces(
        &self,
        begin_frame_args: &BeginFrameArgs,
        mut surface_has_unacked_frame: impl FnMut(SurfaceId) -> bool,
    ) -> bool {
        self.surface_states_.iter().any(|(id, state)| {
            state.IsPending(begin_frame_args.frame_id) && !surface_has_unacked_frame(*id)
        })
    }
    pub fn HasDamageDueToInteraction(&self) -> bool {
        self.has_surface_damage_due_to_interaction_
    }
    pub fn GetEarliestInputGenerationTimeOfDamagedSurfaces(&self) -> Option<Instant> {
        self.earliest_input_timestamp_
    }
    pub fn DidFinishDisplayFrame(&mut self) {
        self.has_surface_damage_due_to_interaction_ = false;
        self.earliest_input_timestamp_ = None;
    }

    // Source: components/viz/service/display/display_damage_tracker.h:98-137
    // Source: components/viz/service/display/display_damage_tracker.cc:141-242
    pub fn OnSurfaceDamaged(
        &mut self,
        id: SurfaceId,
        ack: BeginFrameAck,
        interaction: HandleInteraction,
        contributes_to_display: bool,
        earliest_input: Option<Instant>,
    ) -> bool {
        let display_damaged =
            ack.has_damage && (contributes_to_display || Some(id) == self.root_surface_id_);
        if display_damaged {
            self.surfaces_to_ack_on_next_draw_.push(id);
        }
        self.ProcessSurfaceDamage(id, ack, display_damaged, interaction, earliest_input);
        display_damaged
    }
    pub fn OnSurfaceDamageExpected(&mut self, id: SurfaceId, args: BeginFrameArgs) -> bool {
        let relevant = self.CheckBeginFrameSourceId(args.frame_id.source_id);
        self.surface_states_
            .get_or_insert_with(id, SurfaceBeginFrameState::default)
            .OnBeginFrame(if args.IsValid() { args.frame_id } else { BeginFrameId::default() });
        relevant
    }
    pub fn RunDrawCallbacks(&mut self, contained: &FlatSet<SurfaceId>) -> Vec<SurfaceId> {
        let result: FlatSet<_> = std::mem::take(&mut self.surfaces_to_ack_on_next_draw_)
            .into_iter()
            .chain(contained.iter().copied())
            .collect();
        result.into_iter().collect()
    }
    pub fn CheckBeginFrameSourceId(&self, source_id: u64) -> bool {
        self.begin_frame_source_id_.is_none_or(|id| id == source_id)
            || source_id == BeginFrameArgs::kManualSourceId
    }
    pub fn CheckForDisplayDamage(
        &self,
        id: SurfaceId,
        previously_contained: &FlatSet<SurfaceId>,
    ) -> bool {
        previously_contained.contains(&id)
    }

    // Source: components/viz/service/display/display_damage_tracker.h:138-159
    // Source: components/viz/service/display/display_damage_tracker.cc:243-314

    /// CPU pass damage accumulation used by the current Engine adapter. This is
    /// the resolved-frame damage state consumed by SurfaceAggregator.
    pub fn State(&self, id: SurfaceId) -> Option<&SurfaceDamageState> {
        self.states_.get(&id)
    }
}

pub fn UnionRect(lhs: Rect, rhs: Rect) -> Rect {
    let mut result = lhs;
    result.Union(rhs);
    result
}

impl IDisplayDamageEngine for DisplayDamageEngine {
    fn SetNewRootSurface(&mut self, id: SurfaceId) {
        self.root_surface_id_ = Some(id);
        self.root_frame_missing_ = true;
        self.SetRootSurfaceDamaged();
    }
    fn SetRootFrameMissing(&mut self, missing: bool) {
        self.root_frame_missing_ = missing;
    }
    fn UpdateFrame(
        &mut self,
        id: SurfaceId,
        frame: &CompositorFrame,
        previous: Option<&CompositorFrame>,
    ) -> SurfaceDamageState {
        let token = frame.metadata.frame_token;
        let old = self.states_.get(&id);
        let continuous = old.is_none_or(|state| {
            state.continuous && state.producer_token.checked_add(1) == Some(token)
        });
        let damage_start_token = old
            .and_then(|state| state.damage_start_token)
            .or(Some(token));
        let pass_damage = frame
            .render_pass_list
            .iter()
            .map(|pass| {
                let damage = previous
                    .and_then(|old_frame| {
                        old_frame
                            .render_pass_list
                            .iter()
                            .find(|old| old.id == pass.id)
                    })
                    .map(|old_pass| {
                        if old_pass.output_rect == pass.output_rect {
                            UnionRect(
                                old.and_then(|state| state.pass_damage.get(&pass.id))
                                    .copied()
                                    .unwrap_or_default(),
                                pass.damage_rect,
                            )
                        } else {
                            pass.output_rect
                        }
                    })
                    .unwrap_or(pass.damage_rect);
                (pass.id, damage)
            })
            .collect();
        let state = SurfaceDamageState {
            producer_token: token,
            damage_start_token,
            continuous,
            pass_damage,
        };
        self.states_.insert(id, state.clone());
        if Some(id) == self.root_surface_id_ {
            self.root_frame_missing_ = false;
            self.expecting_resize_damage_ = false;
        }
        state
    }
    fn Damage(&self, id: SurfaceId, pass: RenderPassId, fallback: Rect) -> Rect {
        self.states_
            .get(&id)
            .and_then(|state| state.pass_damage.get(&pass))
            .copied()
            .unwrap_or(fallback)
    }
    fn DidFinishFrame(&mut self, id: SurfaceId) {
        if let Some(state) = self.states_.get_mut(&id) {
            state.damage_start_token = None;
            state.continuous = true;
            for rect in state.pass_damage.values_mut() {
                *rect = Rect::default();
            }
        }
        self.DidFinishDisplayFrame();
    }
    fn OnSurfaceMarkedForDestruction(&mut self, id: SurfaceId) {
        self.surface_states_.remove(&id);
        self.states_.remove(&id);
    }
    fn IsDamageContinuous(&self, id: SurfaceId) -> bool {
        self.State(id).is_none_or(|state| state.continuous)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn acknowledgements_are_ordered_within_one_source() {
        let mut state = SurfaceBeginFrameState::default();
        let first = BeginFrameId { source_id: 8, sequence_number: 3 };
        let next = BeginFrameId { sequence_number: 4, ..first };
        state.OnBeginFrame(next);
        assert!(!state.Acknowledge(BeginFrameId::default()));
        assert!(state.Acknowledge(first));
        assert!(state.IsPending(next));
        assert!(state.Acknowledge(next));
        assert!(!state.Acknowledge(first));
        assert!(!state.IsPending(next));
    }

    #[test]
    fn a_replaced_source_can_acknowledge_from_a_lower_id() {
        let mut damage = DisplayDamageEngine::default();
        let surface = SurfaceId::default();
        for source_id in [9, 2] {
            let args = BeginFrameArgs {
                frame_id: BeginFrameId { source_id, sequence_number: 1 },
                interval: BeginFrameArgs::DefaultInterval(),
                ..Default::default()
            };
            damage.OnSurfaceDamageExpected(surface, args.clone());
            assert!(damage.HasPendingSurfaces(&args, |_| false));
            assert!(!damage.HasPendingSurfaces(&args, |_| true));
            damage.ProcessSurfaceDamage(
                surface,
                BeginFrameAck::new(&args, false),
                false,
                HandleInteraction::NoChange,
                None,
            );
            assert!(!damage.HasPendingSurfaces(&args, |_| false));
        }
    }
}
