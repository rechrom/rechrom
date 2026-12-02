// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Snapped container-query scroll snapshots (Blink SnappedQueryScrollSnapshot).
#![allow(non_snake_case)]
use super::*;

/// CSS SnappedQueryScrollSnapshot keeps only its two source target identities;
/// native scroller geometry and CSS matching remain with their original owners.
#[derive(Default)]
pub(super) struct SnappedQueryScrollSnapshot {
    pub(super) target_x: Option<usize>,
    pub(super) target_y: Option<usize>,
    pub(super) current_x: Option<usize>,
    pub(super) current_y: Option<usize>,
}

// No Page caller drives the snapped-query snapshot owner yet.
#[allow(dead_code)]
impl DocumentStyleEngine {
    pub(crate) fn TakeSnappedQuerySubscriptionRequests(&mut self) -> Vec<usize> {
        let requests = self
            .snapped_query_dependencies
            .borrow()
            .difference(&self.snapped_query_bound_dependencies)
            .copied()
            .collect::<Vec<_>>();
        requests
    }
    pub(crate) fn MarkSnappedQuerySubscriptionBound(&mut self, node: usize) {
        self.snapped_query_bound_dependencies.insert(node);
    }
    pub(crate) fn ForgetSnappedQueryScrollSnapshot(&mut self, scroller: foundation::CompositorElementId) {
        self.snapped_query_snapshots.remove(&scroller);
    }
    pub(crate) fn EnsureSnappedQueryScrollSnapshot(&mut self, scroller: foundation::CompositorElementId) {
        self.snapped_query_snapshots.entry(scroller).or_default();
    }
    pub(crate) fn SnappedQuerySnapshotSources(&self) -> Vec<foundation::CompositorElementId> {
        self.snapped_query_snapshots.keys().copied().collect()
    }
    pub(crate) fn ObserveSnappedQueryTargets(
        &mut self,
        owner: &mut DOM,
        scroller: foundation::CompositorElementId,
        x: Option<usize>,
        y: Option<usize>,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        // PLSA.cc:3600-3626: ensure only if an actual target evaluator depends
        // on snapped. A pre-existing snapshot remains a source frame client.
        let depends = [x, y]
            .into_iter()
            .flatten()
            .any(|node| self.snapped_query_dependencies.borrow().contains(&node));
        if depends {
            self.EnsureSnappedQueryScrollSnapshot(scroller);
        }
        let Some(snapshot) = self.snapped_query_snapshots.get_mut(&scroller) else {
            return Ok(false);
        };
        let changed = snapshot.current_x != x || snapshot.current_y != y;
        snapshot.current_x = x;
        snapshot.current_y = y;
        Ok(changed)
    }
    /// PostLayoutSnapshotClient::UpdateSnapshot, snapped_query_scroll_snapshot.cc:29-57;
    /// ContainerQueryEvaluator::SetPendingSnappedStateFromScrollSnapshot, cc386-409.
    pub(crate) fn UpdateSnappedQuerySnapshots(
        &mut self,
        owner: &mut DOM,
    ) -> Result<bool, DocumentStyleError> {
        self.EnsureAttached()?;
        if owner.GetDocument().RootHandle() != self.document {
            return Err(DocumentStyleError::WrongDocument);
        }
        let mut updates = Vec::new();
        for snapshot in self.snapped_query_snapshots.values_mut() {
            let mut changed = Vec::new();
            if snapshot.target_x != snapshot.current_x {
                changed.extend([snapshot.target_x, snapshot.current_x]);
                snapshot.target_x = snapshot.current_x;
            }
            if snapshot.target_y != snapshot.current_y {
                changed.extend([snapshot.target_y, snapshot.current_y]);
                snapshot.target_y = snapshot.current_y;
            }
            for target in changed.into_iter().flatten() {
                updates.push((
                    target,
                    (if snapshot.target_x == Some(target) {
                        1
                    } else {
                        0
                    }) | (if snapshot.target_y == Some(target) {
                        2
                    } else {
                        0
                    }),
                ));
            }
        }
        let mut did_change = false;
        for (node, flags) in updates {
            if !self.snapped_query_dependencies.borrow().contains(&node) {
                continue;
            }
            let Some(style) = owner
                .GetDocument()
                .ResolvedStyleFor(node)
                .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() })
            else {
                continue;
            };
            let mut state = self
                .container_states
                .get(&node)
                .cloned()
                .unwrap_or_else(|| {
                    let mut state = ContainerState::SizeOnly(0., 0., style.GetWritingDirection());
                    state.width = None;
                    state.height = None;
                    state
                });
            state.snapped = flags;
            state.snapped_state_available = true;
            did_change |= self.SetContainerState(owner, node, Some(state))?;
        }
        Ok(did_change)
    }
}
