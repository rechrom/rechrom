// Copyright 2026 The Chromium Authors. BSD license; see Chromium LICENSE.
// Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15
// Source: menu_safe_triangle.h:38-137; .cc:25-391.
// Geometry and deferred actions remain on the document's canonical rare owner;
// the source algorithm lends each individual fact across the package boundary.
#![allow(non_snake_case, non_upper_case_globals, non_camel_case_types)]

mod geometry;
use dom_values::popup_types::*;
use gfx::QuadF;
use popup_context::{InterestChange, PointerDomError, PopupContext, PopupTask};

/// A synchronous borrow of the Document, its menu queries and replay target.
pub struct MenuTriangleInput<'a> {
    pub frame: &'a PopupContext<'a>,
    pub host: &'a dyn IMenuTriangleHost,
}

// Kept: MenuSafeTriangle reads the HTMLElement stack and replays deferred
// Element transitions after the active owner has been detached.
pub trait IMenuTriangleHost {
    fn IsTopmostMenu(&self, submenu: u64) -> bool;
    fn IsInMenuChain(&self, submenu: u64, target: u64) -> bool;
    fn Replay(&self, change: InterestChange) -> Result<(), PointerDomError>;
}

pub enum MenuTriangleEvent {
    PopoverShown { node: u64, invoker: Option<u64> },
    Recheck,
    Expire(MenuTriangleId),
}

// Kept: Page-selected MenuSafeTriangle geometry and deferral policy
// (menu_safe_triangle.cc:43-391).
pub trait IMenuTriangleEngine {
    fn Handle(
        &self,
        input: &MenuTriangleInput<'_>,
        event: MenuTriangleEvent,
    ) -> Result<(), PointerDomError>;
    fn ShouldDefer(
        &self,
        input: &MenuTriangleInput<'_>,
        change: InterestChange,
    ) -> Result<bool, PointerDomError>;
}

pub struct MenuTriangleEngine;
impl IMenuTriangleEngine for MenuTriangleEngine {
    fn Handle(
        &self,
        e: &MenuTriangleInput<'_>,
        event: MenuTriangleEvent,
    ) -> Result<(), PointerDomError> {
        match event {
            MenuTriangleEvent::PopoverShown { node, invoker } => {
                if let Some(invoker) = invoker {
                    let opens_submenu = e.frame.Read(|d| {
                        d.PopupLifecycleState().menu_elements_enabled
                            && d.FindNodeById(invoker).is_some_and(|index| {
                                d.Node(index).IsHTMLElement("menuitem")
                                    && d.MenuItemInvokedSubmenu(index)
                                        .is_some_and(|submenu| d.Node(submenu).Id() == node)
                            })
                    });
                    if opens_submenu {
                        geometry::MaybeCreate(e, invoker, node)?;
                    }
                }
            }
            MenuTriangleEvent::Recheck => {
                if let Some(id) = e.GetMenuSafeTriangle() {
                    geometry::Recheck(e, id)?;
                }
            }
            MenuTriangleEvent::Expire(id) => {
                if e.GetMenuSafeTriangle() == Some(id) {
                    Finish(e, id, true)?;
                }
            }
        }
        Ok(())
    }
    fn ShouldDefer(
        &self,
        e: &MenuTriangleInput<'_>,
        change: InterestChange,
    ) -> Result<bool, PointerDomError> {
        let Some(id) = e.GetMenuSafeTriangle() else {
            return Ok(false);
        };
        match change {
            InterestChange::Gain(g) => {
                ShouldDeferInterestGained(e, id, g.invoker, g.target, g.state)
            }
            InterestChange::Loss(l) => {
                ShouldDeferInterestLost(e, id, l.invoker, l.target, l.cancelable, l.behavior)
            }
        }
    }
}
#[derive(Clone, Copy)]
struct TriangleFacts {
    invoker: u64,
    submenu: u64,
    triangle: QuadF,
    submenu_quad: QuadF,
}

// Source .cc:272-295. The current triangle is detached before replaying the
// source deferred losses then gains. Those events may create a new owner.
fn Finish(
    e: &MenuTriangleInput<'_>,
    id: MenuTriangleId,
    from_timer: bool,
) -> Result<(), PointerDomError> {
    // Move both queues out in one borrow. Replay may synchronously open a
    // different submenu. No callback may clear or consume that new owner.
    let data = e.frame.Write(|d| {
        let state = d.PopupLifecycleStateMut();
        assert_eq!(state.active_menu_triangle.take(), Some(id));
        state.menu_triangles.remove(&id).expect("active triangle")
    });
    let result = (|| {
        for loss in data.deferred_losses {
            e.host.Replay(InterestChange::Loss(loss))?;
        }
        for gain in data.deferred_gains {
            e.host.Replay(InterestChange::Gain(gain))?;
        }
        Ok(())
    })();
    if !from_timer {
        if let Some(task) = data.expire_task {
            e.frame
                .Services()
                .expect("existing triangle retains task service")
                .CancelTask(task);
        }
    }
    result
}
// Source .cc:301-331.
fn ShouldDeferInterestGained(
    e: &MenuTriangleInput<'_>,
    id: MenuTriangleId,
    invoker: u64,
    target: u64,
    state: InterestState,
) -> Result<bool, PointerDomError> {
    if e.RemoveLosses(id, invoker) {
        return Ok(true);
    }
    let facts = e.Facts(id).expect("active triangle retains nodes");
    if e.InclusiveFlatAncestor(facts.submenu, invoker) {
        Finish(e, id, false)?;
        return Ok(false);
    }
    if e.InclusiveFlatAncestor(facts.invoker, invoker) {
        return Ok(false);
    }
    if e.UpdateGain(id, invoker, state) {
        return Ok(true);
    }
    e.PushGain(
        id,
        DeferredInterestGain {
            invoker,
            target,
            state,
        },
    );
    Ok(true)
}

// Source .cc:333-389.
fn ShouldDeferInterestLost(
    e: &MenuTriangleInput<'_>,
    id: MenuTriangleId,
    invoker: u64,
    target: u64,
    cancelable: InterestLostCancelable,
    behavior: InterestLostPopoverBehavior,
) -> Result<bool, PointerDomError> {
    if e.RemoveGains(id, invoker) {
        return Ok(true);
    }
    let facts = e.Facts(id).expect("active triangle retains nodes");
    if !e.host.IsInMenuChain(facts.submenu, target) {
        return Ok(false);
    }
    if e.UpdateLoss(id, invoker, cancelable, behavior) {
        return Ok(true);
    }
    e.PushLoss(
        id,
        DeferredInterestLoss {
            invoker,
            target,
            cancelable,
            behavior,
        },
    );
    Ok(true)
}

impl MenuTriangleInput<'_> {
    fn Create(
        &self,
        invoker: u64,
        submenu: u64,
        triangle: gfx::QuadF,
        submenu_quad: gfx::QuadF,
    ) -> Result<MenuTriangleId, PointerDomError> {
        let services = self.frame.Services()?;
        let id = self.frame.Write(|d| {
            let s = d.PopupLifecycleStateMut();
            s.next_menu_triangle_id = s
                .next_menu_triangle_id
                .checked_add(1)
                .expect("MenuSafeTriangle identity exhausted");
            let id = MenuTriangleId(s.next_menu_triangle_id);
            s.menu_triangles.insert(
                id,
                dom::popup_state::MenuSafeTriangleData {
                    invoker: Some(invoker),
                    submenu: Some(submenu),
                    triangle,
                    submenu_quad,
                    deferred_gains: Vec::new(),
                    deferred_losses: Vec::new(),
                    expire_task: None,
                },
            );
            id
        });
        let task = services.PostTask(1.0, PopupTask::MenuTriangleExpire { triangle: id });
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("new source triangle")
                .expire_task = Some(task)
        });
        Ok(id)
    }

    fn SetMenuSafeTriangle(&self, id: MenuTriangleId) {
        self.frame.Write(|d| {
            let active = &mut d.PopupLifecycleStateMut().active_menu_triangle;
            assert!(
                active.is_none(),
                "Document already has an active menu triangle"
            );
            *active = Some(id);
        });
    }
    fn GetMenuSafeTriangle(&self) -> Option<MenuTriangleId> {
        self.frame
            .Read(|d| d.PopupLifecycleState().active_menu_triangle)
    }
    fn Facts(&self, id: MenuTriangleId) -> Option<TriangleFacts> {
        self.frame.Read(|d| {
            let data = d.PopupLifecycleState().menu_triangles.get(&id)?;
            Some(TriangleFacts {
                invoker: data.invoker?,
                submenu: data.submenu?,
                triangle: data.triangle,
                submenu_quad: data.submenu_quad,
            })
        })
    }
    fn InclusiveFlatAncestor(&self, ancestor: u64, node: u64) -> bool {
        self.frame.Read(|d| {
            d.FindNodeById(ancestor)
                .zip(d.FindNodeById(node))
                .is_some_and(|(ancestor, node)| d.ContainsNodeInTree(ancestor, node, true))
        })
    }
    fn RemoveLosses(&self, id: MenuTriangleId, invoker: u64) -> bool {
        self.frame.Write(|d| {
            let losses = &mut d
                .PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_losses;
            let before = losses.len();
            losses.retain(|data| data.invoker != invoker);
            before != losses.len()
        })
    }
    fn RemoveGains(&self, id: MenuTriangleId, invoker: u64) -> bool {
        self.frame.Write(|d| {
            let gains = &mut d
                .PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_gains;
            let before = gains.len();
            gains.retain(|data| data.invoker != invoker);
            before != gains.len()
        })
    }
    fn UpdateGain(&self, id: MenuTriangleId, invoker: u64, state: InterestState) -> bool {
        self.frame.Write(|d| {
            let gains = &mut d
                .PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_gains;
            if let Some(data) = gains.iter_mut().find(|data| data.invoker == invoker) {
                data.state = state;
                true
            } else {
                false
            }
        })
    }
    fn UpdateLoss(
        &self,
        id: MenuTriangleId,
        invoker: u64,
        cancelable: InterestLostCancelable,
        behavior: InterestLostPopoverBehavior,
    ) -> bool {
        self.frame.Write(|d| {
            let losses = &mut d
                .PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_losses;
            if let Some(data) = losses.iter_mut().find(|data| data.invoker == invoker) {
                data.cancelable = cancelable;
                data.behavior = behavior;
                true
            } else {
                false
            }
        })
    }
    fn PushGain(&self, id: MenuTriangleId, gain: DeferredInterestGain) {
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_gains
                .push(gain)
        });
    }
    fn PushLoss(&self, id: MenuTriangleId, loss: DeferredInterestLoss) {
        self.frame.Write(|d| {
            d.PopupLifecycleStateMut()
                .menu_triangles
                .get_mut(&id)
                .expect("active triangle")
                .deferred_losses
                .push(loss)
        });
    }
}
