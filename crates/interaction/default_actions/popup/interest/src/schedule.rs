// Copyright The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: element.cc:1930-2086,12865-13148.
use crate::InterestInput;
use dom_values::popup_types::InterestState;
use popup_context::{PointerDomError, PopupTask};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum InterestSource {
    Hover,
    DeHover,
    Focus,
    Blur,
}

// Source: element.cc:13037-13061. An insertion-ordered set follows the same
// original owners; only this source algorithm's small ancestor worklist exists.
fn AllSources(e: &InterestInput<'_>, node: u64, seen: &mut HashSet<u64>, out: &mut Vec<u64>) {
    if let Some(upstream) = e.SourceInterestInvoker(node) {
        if seen.insert(upstream) {
            out.push(upstream);
            AllSources(e, upstream, seen, out);
        }
    }
    if let Some(parent) = e.frame.ParentElementOrLocalOwner(node) {
        if !seen.contains(&parent) {
            AllSources(e, parent, seen, out);
        }
    }
}

// Source: element.cc:13097-13148.
fn Schedule(
    e: &InterestInput<'_>,
    node: u64,
    source: InterestSource,
) -> Result<(), PointerDomError> {
    let has_data = e.HasInvokerData(node);
    let mut upstream = Vec::new();
    AllSources(e, node, &mut HashSet::new(), &mut upstream);
    if matches!(source, InterestSource::Hover | InterestSource::Focus) {
        let mut suppress = false;
        if has_data {
            e.CancelLostTask(node);
            let suppression = e.TakeSuppressNextFocusInterest(node);
            suppress = source == InterestSource::Focus && suppression;
        }
        for upstream in upstream {
            e.CancelLostTask(upstream);
        }
        if e.InterestForElement(node).is_some()
            && !suppress
            && (!has_data || e.GetInterestState(node) == InterestState::NoInterest)
        {
            e.ScheduleGainedTask(node)?;
        }
    } else {
        if has_data {
            e.CancelGainedTask(node);
            if e.GetInterestState(node) == InterestState::FullInterest {
                e.ScheduleLostTask(node)?;
            }
        }
        for upstream in upstream {
            e.ScheduleLostTask(upstream)?;
        }
    }
    Ok(())
}

// Source: element.cc:13080-13095.
pub(super) fn HandleInterestForHoverOrFocus(
    e: &InterestInput<'_>,
    node: u64,
    source: InterestSource,
) -> Result<(), PointerDomError> {
    if !e.IsInActiveTreeScope(node) {
        return Ok(());
    }
    let mut current = Some(node);
    while let Some(node) = current {
        Schedule(e, node, source)?;
        current = e.frame.ParentElementOrLocalOwner(node);
    }
    Ok(())
}

// Source: element.cc:2078-2086.
pub(super) fn HandlePointerEventsForInterestFor(
    e: &InterestInput<'_>,
    node: u64,
    event_type: &str,
) -> Result<(), PointerDomError> {
    let source = if event_type == "pointerover" {
        InterestSource::Hover
    } else {
        assert_eq!(event_type, "pointerout");
        InterestSource::DeHover
    };
    HandleInterestForHoverOrFocus(e, node, source)
}

impl InterestInput<'_> {
    pub(super) fn Cancel(&self, node: u64, gained: bool) {
        let task = self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .interest_invokers
                .get_mut(&node)
                .and_then(|data| {
                    if gained {
                        data.gained_task.take()
                    } else {
                        data.lost_task.take()
                    }
                })
        });
        if let Some(task) = task {
            if let Ok(services) = self.frame.Services() {
                services.CancelTask(task);
            }
        }
    }
    // Source element.cc:12910-12977; element.h:300-301.
    fn Schedule(&self, node: u64, gained: bool) -> Result<(), PointerDomError> {
        let delay = self.frame.Read(|d| {
            let node = d.FindNodeById(node)?;
            let style = d.ResolvedStyleFor(node)?.ComputedStyle()?;
            if style.IsEnsuredInDisplayNone() {
                return None;
            }
            let delay = if gained {
                style.InterestDelayStart()
            } else {
                style.InterestDelayEnd()
            };
            Some(if delay.IsNormal() {
                if gained {
                    0.5
                } else {
                    0.25
                }
            } else {
                delay.DelaySeconds()
            })
        });
        let Some(delay) = delay.filter(|delay| delay.is_finite()) else {
            return Ok(());
        };
        assert!(delay >= 0.0);
        let target = if gained {
            self.InterestForElement(node)
        } else {
            self.ActiveTarget(node)
        };
        let Some(target) = target else {
            return Ok(());
        };
        let services = self.frame.Services()?;
        self.Cancel(node, gained);
        let task = services.PostTask(
            delay,
            if gained {
                PopupTask::InterestGained {
                    invoker: node,
                    target,
                }
            } else {
                PopupTask::InterestLost {
                    invoker: node,
                    target,
                }
            },
        );
        self.frame.Write(|d| {
            let data = d
                .PopupLifecycleStateMut()
                .interest_invokers
                .entry(node)
                .or_default();
            if gained {
                data.gained_task = Some(task);
            } else {
                data.lost_task = Some(task);
            }
        });
        Ok(())
    }
    fn HasInvokerData(&self, node: u64) -> bool {
        self.frame.Read(|d| {
            d.PopupLifecycleState()
                .interest_invokers
                .contains_key(&node)
        })
    }
    fn TakeSuppressNextFocusInterest(&self, node: u64) -> bool {
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .interest_invokers
                .get_mut(&node)
                .is_some_and(|data| std::mem::take(&mut data.suppress_next_focus_interest))
        })
    }
    fn CancelGainedTask(&self, node: u64) {
        self.Cancel(node, true)
    }
    pub(super) fn CancelLostTask(&self, node: u64) {
        self.Cancel(node, false)
    }
    fn ScheduleGainedTask(&self, node: u64) -> Result<(), PointerDomError> {
        self.Schedule(node, true)
    }
    fn ScheduleLostTask(&self, node: u64) -> Result<(), PointerDomError> {
        self.Schedule(node, false)
    }
}
