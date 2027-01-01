//! Canonical Element-owned DisplayLockContext.
//! Chromium: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
//! Source: core/display_lock/display_lock_context.h:28-172,301-328,454-605;
//! display_lock_context.cc:82-159,253-328,363-410,413-512,547-629,879-933,
//! 960-1005,1102-1108,1220-1308.
#![allow(non_snake_case)]
use super::editing_node::DOMNodeClass;
use super::{DOMNamespace, DOMNode, DOMNodeType, PersistentDocument};
use foundation::{Persistent};
use style_values::{EContentVisibility};
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use std::cell::{Ref, RefCell, RefMut};
use std::collections::HashSet;

mod forced_scope;
pub use forced_scope::{DisplayLockForcedEffect, DisplayLockForcedScopeHandle};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u16)]
pub enum DisplayLockActivationReason {
    Accessibility = 1 << 0,
    FindInPage = 1 << 1,
    FragmentNavigation = 1 << 2,
    ScriptFocus = 1 << 3,
    ScrollIntoView = 1 << 4,
    Selection = 1 << 5,
    SimulatedClick = 1 << 6,
    UserFocus = 1 << 7,
    ViewportIntersection = 1 << 8,
    Viewport = (1 << 0) | (1 << 5) | (1 << 7) | (1 << 8),
    Any = (1 << 9) - 1,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum DisplayLockForcedPhase {
    #[default]
    None,
    StyleAndLayoutTree,
    Layout,
    PrePaint,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplayLockRenderAffectingState {
    IntersectsViewport,
    SubtreeHasFocus,
    SubtreeHasSelection,
    AutoUnlockedForPrint,
    SubtreeHasTopLayerElement,
    DescendantIsViewTransitionElement,
    DescendantIsAnchorTarget,
    HasScrollerWithScrollMarkerGroup,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayLockLifecycleInputs {
    pub has_view: bool,
    pub screen_reader_active: bool,
    pub skipped_container_recalc: bool,
}
#[derive(Clone, Debug, Default)]
pub(super) struct DisplayLockDocumentState {
    contexts: HashSet<usize>,
    forced_activatable_count: u32,
    locked_count: u32,
    blocking_all_activation_count: u32,
    inputs: DisplayLockLifecycleInputs,
    forced_scopes: Vec<DisplayLockForcedScopeHandle>,
    forced_effects: std::collections::VecDeque<DisplayLockForcedEffect>,
    forced_render_warnings: u32,
    /// DisplayLockDocumentState::intersection_observer_
    /// (display_lock_document_state.h:209), created by the frame view's
    /// EnsureIntersectionObserver (display_lock_document_state.cc:110-138).
    activation_observer: DisplayLockActivationObserver,
    /// Register/UnregisterDisplayLockActivationObservation calls
    /// (display_lock_document_state.cc:100-108) made while Style or a
    /// display-lock transaction holds the Document: (node id, observe). The
    /// frame view applies them to `activation_observer` before its next
    /// post-layout observation computes (IntersectionObserver::observe only
    /// records the target; nothing is computed before that step).
    activation_observation_changes: Vec<(u64, bool)>,
}
/// The DisplayLockDocumentState's one viewport-activation IntersectionObserver.
#[derive(Clone, Default)]
struct DisplayLockActivationObserver(Option<std::rc::Rc<intersection_observer::IntersectionObserver>>);
impl std::fmt::Debug for DisplayLockActivationObserver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DisplayLockActivationObserver")
            .field(&self.0.is_some())
            .finish()
    }
}
#[derive(Clone, Copy)]
struct Environment {
    connected_to_view: bool,
    forced_activatable: bool,
    screen_reader_active: bool,
    skipped_container_recalc: bool,
}
#[derive(Clone, Debug, Default)]
struct ForcedInfo {
    style: u32,
    layout: u32,
    prepaint: u32,
}
impl ForcedInfo {
    fn is_forced(&self, phase: DisplayLockForcedPhase) -> bool {
        match phase {
            DisplayLockForcedPhase::None => panic!("none is not a forced update phase"),
            DisplayLockForcedPhase::StyleAndLayoutTree => {
                self.style != 0 || self.layout != 0 || self.prepaint != 0
            }
            DisplayLockForcedPhase::Layout => self.layout != 0 || self.prepaint != 0,
            DisplayLockForcedPhase::PrePaint => self.prepaint != 0,
        }
    }
    fn start(&mut self, phase: DisplayLockForcedPhase) {
        let count = match phase {
            DisplayLockForcedPhase::None => return,
            DisplayLockForcedPhase::StyleAndLayoutTree => &mut self.style,
            DisplayLockForcedPhase::Layout => &mut self.layout,
            DisplayLockForcedPhase::PrePaint => &mut self.prepaint,
        };
        *count = count
            .checked_add(1)
            .expect("display-lock forced phase overflow");
    }
    fn end(&mut self, phase: DisplayLockForcedPhase) {
        let count = match phase {
            DisplayLockForcedPhase::None => return,
            DisplayLockForcedPhase::StyleAndLayoutTree => &mut self.style,
            DisplayLockForcedPhase::Layout => &mut self.layout,
            DisplayLockForcedPhase::PrePaint => &mut self.prepaint,
        };
        *count = count
            .checked_sub(1)
            .expect("display-lock forced phase underflow");
    }
}
#[derive(Clone, Debug)]
pub(super) struct DisplayLockContext {
    is_locked: bool,
    state: EContentVisibility,
    activation_mask: u16,
    forced: ForcedInfo,
    lock_requested: bool,
    set_requested_state_scope: bool,
    intersects_viewport: bool,
    subtree_has_focus: bool,
    subtree_has_selection: bool,
    auto_unlocked_until_lifecycle: bool,
    auto_unlocked_for_print: bool,
    subtree_has_top_layer: bool,
    descendant_is_view_transition: bool,
    descendant_is_anchor_target: bool,
    has_scroller_with_scroll_marker_group: bool,
    keep_unlocked_count: u32,
    needs_deferred_not_intersecting_signal: bool,
    had_viewport_notification: bool,
    /// DisplayLockContext::is_observed_ (display_lock_context.h).
    is_observed: bool,
    had_lifecycle_since_unlock: bool,
    pending_subtree_checks: bool,
    pending_top_layer_check: bool,
    pending_clear_top_layer: bool,
    pub(super) is_details_slot_element: bool,
    is_hidden_until_found: bool,
    /// DisplayLockContext::child_layout_was_blocked_
    /// (display_lock_context.h:524): the last layout of the element skipped
    /// its clean children (NotifyChildLayoutWasBlocked).
    child_layout_was_blocked: bool,
    /// The `layout_object->NeedsLayout()` term of IsElementDirtyForLayout
    /// (display_lock_context.cc:818-824): the element's LayoutObject was laid
    /// out with its traversal blocked while its children were dirty, so its
    /// child dirty bits stayed set (layout_object.h:4139-4150). Layout reports
    /// it through the same notification; DidLayoutChildren clears it.
    layout_object_needs_layout: bool,
}

impl DOMNode {
    // An unlocked element can still own a context. Presence checks and
    // read-only layout/paint walks must never create or register one.
    fn HasDisplayLockContext(&self) -> bool {
        self.display_lock_context.get().is_some()
    }

    pub(super) fn GetDisplayLockContext(&self) -> Option<Ref<'_, DisplayLockContext>> {
        Some(self.display_lock_context.get()?.borrow())
    }

    fn GetDisplayLockContextMut(&self) -> Option<RefMut<'_, DisplayLockContext>> {
        Some(self.display_lock_context.get()?.borrow_mut())
    }
}

impl Default for DisplayLockContext {
    fn default() -> Self {
        Self {
            is_locked: false,
            state: EContentVisibility::kVisible,
            activation_mask: DisplayLockActivationReason::Any as u16,
            forced: ForcedInfo::default(),
            lock_requested: false,
            set_requested_state_scope: false,
            intersects_viewport: false,
            subtree_has_focus: false,
            subtree_has_selection: false,
            auto_unlocked_until_lifecycle: false,
            auto_unlocked_for_print: false,
            subtree_has_top_layer: false,
            descendant_is_view_transition: false,
            descendant_is_anchor_target: false,
            has_scroller_with_scroll_marker_group: false,
            keep_unlocked_count: 0,
            needs_deferred_not_intersecting_signal: false,
            had_viewport_notification: false,
            is_observed: false,
            had_lifecycle_since_unlock: false,
            pending_subtree_checks: false,
            pending_top_layer_check: false,
            pending_clear_top_layer: false,
            is_details_slot_element: false,
            is_hidden_until_found: false,
            child_layout_was_blocked: false,
            layout_object_needs_layout: false,
        }
    }
}
impl DisplayLockContext {
    fn IsActivatable(&self, reason: DisplayLockActivationReason) -> bool {
        self.activation_mask & reason as u16 != 0
    }
    fn ShouldStyleChildren(&self, env: Environment) -> bool {
        !self.is_locked
            || self
                .forced
                .is_forced(DisplayLockForcedPhase::StyleAndLayoutTree)
            || (self.IsActivatable(DisplayLockActivationReason::Any) && env.forced_activatable)
            || (self.state == EContentVisibility::kAuto
                && self.has_scroller_with_scroll_marker_group)
            || (self.IsActivatable(DisplayLockActivationReason::Accessibility)
                && env.screen_reader_active)
    }
    fn ShouldLayoutChildren(&self, env: Environment) -> bool {
        let result = !self.is_locked
            || self.forced.is_forced(DisplayLockForcedPhase::Layout)
            || (self.IsActivatable(DisplayLockActivationReason::Any) && env.forced_activatable)
            || (self.state == EContentVisibility::kAuto
                && self.has_scroller_with_scroll_marker_group)
            || (env.skipped_container_recalc
                && self.IsActivatable(DisplayLockActivationReason::Accessibility)
                && env.screen_reader_active);
        debug_assert!(!result || self.ShouldStyleChildren(env));
        result
    }
    fn ShouldPrePaintChildren(&self, env: Environment) -> bool {
        let result = !self.is_locked
            || self.forced.is_forced(DisplayLockForcedPhase::PrePaint)
            || (self.IsActivatable(DisplayLockActivationReason::Any) && env.forced_activatable);
        debug_assert!(!result || self.ShouldLayoutChildren(env));
        result
    }
    fn ShouldPaintChildren(&self) -> bool {
        !self.is_locked
    }
    fn RecomputeLockedState(&mut self) {
        debug_assert_eq!(
            self.state == EContentVisibility::kVisible,
            !self.lock_requested
        );
        let should_lock = self.lock_requested
            && (self.state != EContentVisibility::kAuto
                || (!self.intersects_viewport
                    && !self.subtree_has_focus
                    && !self.subtree_has_selection
                    && !self.auto_unlocked_until_lifecycle
                    && !self.auto_unlocked_for_print
                    && !self.subtree_has_top_layer
                    && !self.descendant_is_view_transition
                    && !self.descendant_is_anchor_target));
        if should_lock != self.is_locked {
            self.is_locked = should_lock;
            if !should_lock {
                self.had_lifecycle_since_unlock = false;
            }
        }
    }
    /// DisplayLockContext::UpdateActivationObservationIfNeeded
    /// (display_lock_context.cc:190-224). Returns the observation change
    /// (`Some(true)` Register, `Some(false)` Unregister) the caller hands
    /// to the DisplayLockDocumentState.
    fn UpdateActivationObservationIfNeeded(&mut self, env: Environment) -> Option<bool> {
        // We require observation if we are in 'auto' mode and we're
        // connected to a view.
        let should_observe = self.state == EContentVisibility::kAuto && env.connected_to_view;
        if self.is_observed == should_observe {
            return None;
        }
        self.is_observed = should_observe;
        // The next observation after observing again is synchronous.
        self.had_viewport_notification = false;
        if !should_observe {
            // Not observed: not intersecting (cc:216-222).
            self.SetRenderState(DisplayLockRenderAffectingState::IntersectsViewport, false, env);
        }
        Some(should_observe)
    }
    /// DisplayLockContext::SetRequestedState (display_lock_context.cc:
    /// 82-128). Returns UpdateActivationObservationIfNeeded's change.
    fn SetRequestedState(&mut self, state: EContentVisibility, env: Environment) -> Option<bool> {
        if self.state == state {
            return None;
        }
        self.state = state;
        match state {
            EContentVisibility::kVisible => self.lock_requested = false,
            EContentVisibility::kAuto => {
                self.had_viewport_notification = false;
                self.activation_mask = DisplayLockActivationReason::Any as u16;
                self.lock_requested = true;
            }
            EContentVisibility::kHidden => {
                self.activation_mask = if self.is_hidden_until_found || self.is_details_slot_element
                {
                    DisplayLockActivationReason::FindInPage as u16
                } else {
                    0
                };
                self.lock_requested = true;
            }
        }
        self.RecomputeLockedState();
        // In a new state, we might need to either start or stop observing
        // viewport intersections (cc:105-107).
        let observation = self.UpdateActivationObservationIfNeeded(env);
        self.needs_deferred_not_intersecting_signal = false;
        self.RecomputeLockedState();
        observation
    }
    fn KeepUnlocked(&mut self, count: u32) {
        debug_assert!(count > 0);
        self.keep_unlocked_count = self.keep_unlocked_count.max(count);
        self.auto_unlocked_until_lifecycle = true;
        self.RecomputeLockedState();
    }
    fn SetRenderState(
        &mut self,
        state: DisplayLockRenderAffectingState,
        flag: bool,
        env: Environment,
    ) {
        if (state == DisplayLockRenderAffectingState::SubtreeHasSelection
            && !flag
            && env.forced_activatable)
            || (state == DisplayLockRenderAffectingState::DescendantIsAnchorTarget && !flag)
        {
            self.KeepUnlocked(1);
        }
        match state {
            DisplayLockRenderAffectingState::IntersectsViewport => self.intersects_viewport = flag,
            DisplayLockRenderAffectingState::SubtreeHasFocus => self.subtree_has_focus = flag,
            DisplayLockRenderAffectingState::SubtreeHasSelection => {
                self.subtree_has_selection = flag
            }
            DisplayLockRenderAffectingState::AutoUnlockedForPrint => {
                self.auto_unlocked_for_print = flag
            }
            DisplayLockRenderAffectingState::SubtreeHasTopLayerElement => {
                self.subtree_has_top_layer = flag
            }
            DisplayLockRenderAffectingState::DescendantIsViewTransitionElement => {
                self.descendant_is_view_transition = flag
            }
            DisplayLockRenderAffectingState::DescendantIsAnchorTarget => {
                self.descendant_is_anchor_target = flag
            }
            DisplayLockRenderAffectingState::HasScrollerWithScrollMarkerGroup => {
                self.has_scroller_with_scroll_marker_group = flag;
                return;
            }
        }
        self.RecomputeLockedState();
    }
    fn CommitForActivation(&mut self, reason: DisplayLockActivationReason) {
        debug_assert!(self.is_locked && self.IsActivatable(DisplayLockActivationReason::Any));
        if matches!(
            reason,
            DisplayLockActivationReason::Accessibility
                | DisplayLockActivationReason::FindInPage
                | DisplayLockActivationReason::FragmentNavigation
                | DisplayLockActivationReason::ScrollIntoView
                | DisplayLockActivationReason::SimulatedClick
        ) {
            self.KeepUnlocked(2);
        }
    }

    fn ContentLockState(
        &self,
        env: Environment,
    ) -> crate::node_layout_facts::ContentLockState {
        crate::node_layout_facts::ContentLockState::new(
            self.is_locked,
            self.ShouldLayoutChildren(env),
            self.ShouldPrePaintChildren(env),
            self.ShouldPaintChildren(),
        )
    }
}

impl PersistentDocument {
    /// Source DisplayLockDocumentState::DisplayLockCount, not locked count.
    pub fn DisplayLockCount(&self) -> usize {
        self.display_lock_document_state.borrow().contexts.len()
    }
    /// Inclusive flat ancestors of a canonical DOM range node. DOM range
    /// traversal never includes the separate native pseudo-element aliases.
    pub fn DisplayLockSelectionAncestors(&self, node: usize) -> Vec<u64> {
        let mut result = Vec::new();
        let mut next = Some(node);
        while let Some(node) = next {
            if self.arena[node].HasDisplayLockContext() {
                result.push(self.arena[node].id);
            }
            next = self.FlatTreeParent(node);
        }
        result
    }
    // Source display_lock_document_state.cc:295-298.
    pub fn DisplayLockSelectionRemoved(&mut self) {
        let contexts: Vec<_> = self
            .display_lock_document_state
            .borrow()
            .contexts
            .iter()
            .copied()
            .collect();
        for context in contexts {
            self.NotifyDisplayLockSubtreeLostSelection(context);
        }
    }
    fn DisplayLockEnvironment(&self, element: usize) -> Environment {
        let state = self.display_lock_document_state.borrow();
        Environment {
            connected_to_view: state.inputs.has_view && self.IsConnectedToDocument(element),
            forced_activatable: state.forced_activatable_count != 0,
            screen_reader_active: state.inputs.screen_reader_active,
            skipped_container_recalc: state.inputs.skipped_container_recalc,
        }
    }
    fn IsInclusiveFlatAncestor(&self, ancestor: usize, node: usize) -> bool {
        let mut current = Some(node);
        while let Some(node) = current {
            if node == ancestor {
                return true;
            }
            current = self.FlatTreeParent(node);
        }
        false
    }
    fn DisplayLockSubtreeHasFocus(&self, element: usize) -> bool {
        self.DisplayLockEnvironment(element).connected_to_view
            && self
                .FocusedUserActionElements()
                .any(|focused| self.IsInclusiveFlatAncestor(element, focused))
    }
    fn DisplayLockSubtreeHasTopLayer(&self, element: usize) -> bool {
        self.DisplayLockEnvironment(element).connected_to_view
            && self
                .top_layer_elements
                .iter()
                .filter_map(|id| self.FindNodeById(*id))
                .any(|top| self.IsInclusiveFlatAncestor(element, top))
    }
    pub(super) fn EnsureDisplayLockContext(
        &self,
        element: usize,
    ) -> RefMut<'_, DisplayLockContext> {
        let node = &self.arena[element];
        assert_eq!(node.node_type, DOMNodeType::kElement);
        node.display_lock_context
            .get_or_init(|| {
                let context = DisplayLockContext {
                    subtree_has_focus: self.DisplayLockSubtreeHasFocus(element),
                    subtree_has_top_layer: self.DisplayLockSubtreeHasTopLayer(element),
                    ..Default::default()
                };
                self.display_lock_document_state
                    .borrow_mut()
                    .contexts
                    .insert(element);
                Box::new(RefCell::new(context))
            })
            .borrow_mut()
    }
    /// Element::RecalcOwnStyle, element.cc:5104-5117. The unchanged style owner
    /// is retained unless the original AdjustElementStyle COW branch is needed.
    pub fn AdjustStyleForDisplayLock(
        &self,
        element: usize,
        style: Persistent<ComputedStyle>,
        has_scroller_ancestor: bool,
    ) -> Persistent<ComputedStyle> {
        let source = unsafe { &*style.Get() };
        if !self.arena[element].HasDisplayLockContext()
            && source.IsContentVisibilityVisible()
        {
            return style;
        }
        let (old_state, old_scope) = {
            let mut context = self.EnsureDisplayLockContext(element);
            let values = (context.state, context.set_requested_state_scope);
            if context.state != source.ContentVisibility() {
                context.set_requested_state_scope = true;
            }
            values
        };
        let ((skips_contents, observation), _) = self.ChangeDisplayLock(element, |context, env| {
            let observation = context.SetRequestedState(source.ContentVisibility(), env);
            context.has_scroller_with_scroll_marker_group = has_scroller_ancestor;
            (
                context.state != EContentVisibility::kVisible && context.is_locked,
                observation,
            )
        });
        self.QueueDisplayLockActivationObservation(element, observation);
        if old_state != source.ContentVisibility() {
            self.ForceActiveDisplayLockScopesForElementDuringStyle(element);
            self.EnsureDisplayLockContext(element)
                .set_requested_state_scope = old_scope;
        }
        if skips_contents {
            let mut builder = ComputedStyleBuilder::from_style(source);
            builder.SetSkipsContents(true);
            return Persistent::from_ptr(builder.TakeStyle().cast_mut());
        }
        style
    }
    pub fn DisplayLockContentState(
        &self,
        element: usize,
    ) -> Option<crate::node_layout_facts::ContentLockState> {
        self.arena[element]
            .GetDisplayLockContext()
            .map(|context| context.ContentLockState(self.DisplayLockEnvironment(element)))
    }
    pub fn DisplayLockIsActivatable(
        &self,
        element: usize,
        reason: DisplayLockActivationReason,
    ) -> bool {
        self.arena[element]
            .GetDisplayLockContext()
            .is_some_and(|context| context.IsActivatable(reason))
    }
    pub fn DisplayLockShouldLayoutChildren(&self, element: usize) -> bool {
        self.arena[element]
            .GetDisplayLockContext()
            .is_none_or(|context| {
                context.ShouldLayoutChildren(self.DisplayLockEnvironment(element))
            })
    }
    pub fn DisplayLockAllowsSelectionTraversalForEditing(&self, node: usize) -> bool {
        self.arena[node]
            .GetDisplayLockContext()
            .is_none_or(|context| {
                !context.is_locked || context.IsActivatable(DisplayLockActivationReason::Selection)
            })
    }
    pub fn LockedInclusiveAncestorPreventingLayoutForEditing(&self, node: usize) -> bool {
        // Source utilities.cc:205-214 checks the inclusive element before
        // the exclusive-ancestor helper's connectedness/count fast path.
        if !self.DisplayLockShouldLayoutChildren(node) {
            return true;
        }
        if !self.IsConnectedToDocument(node)
            || self.ShadowHost(node).is_some()
            || self.DisplayLockLockedCount() == 0
        {
            return false;
        }
        let mut current = self.FlatTreeParent(node);
        while let Some(element) = current {
            if !self.DisplayLockShouldLayoutChildren(element) {
                return true;
            }
            current = self.FlatTreeParent(element);
        }
        false
    }
    fn RecordDisplayLockInputChange(&mut self, element: usize, style_changed: bool) {
        if !self.DisplayLockEnvironment(element).connected_to_view {
            return;
        }
        if style_changed {
            self.RecordStyleChange(crate::style_state::StyleChange::Node(element));
        }
        self.RecordDisplayLockLayoutInput(element);
    }
    /// The layout and paint input of a display-lock change on `element`:
    /// its LayoutObject is marked through the next layout tree update.
    fn RecordDisplayLockLayoutInput(&mut self, element: usize) {
        if !self.DisplayLockEnvironment(element).connected_to_view {
            return;
        }
        let id = self.arena[element].id;
        self.style_state.geometry_input_nodes.insert(id);
        self.style_state.paint_style_nodes.insert(id);
        self.style_state
            .impact
            .Merge(crate::style_state::StyleUpdateImpact::LAYOUT);
        self.style_state.measurement_geometry_revision = self
            .style_state
            .measurement_geometry_revision
            .wrapping_add(1);
    }
    /// Completion hook for Lock/Unlock already used by embedders. It changes
    /// actual state only; it does not infer request/mask/forced phases.
    pub fn SetDisplayLockLocked(&mut self, element: usize, locked: bool) {
        let (_, change) = self.ChangeDisplayLock(element, |context, _| {
            context.is_locked = locked;
            if !locked {
                context.had_lifecycle_since_unlock = false;
            }
        });
        if change.phases_changed {
            self.RecordDisplayLockInputChange(element, change.lock_changed);
        }
    }
    pub fn SetDisplayLockRequestedState(&mut self, element: usize, state: EContentVisibility) {
        let previous_scope = {
            let mut context = self.EnsureDisplayLockContext(element);
            if context.state == state {
                return;
            }
            std::mem::replace(&mut context.set_requested_state_scope, true)
        };
        let (observation, change) =
            self.ChangeDisplayLock(element, |context, env| context.SetRequestedState(state, env));
        self.QueueDisplayLockActivationObservation(element, observation);
        if change.phases_changed {
            self.RecordDisplayLockInputChange(element, false);
        }
        self.ForceActiveDisplayLockScopesForElement(element);
        self.EnsureDisplayLockContext(element)
            .set_requested_state_scope = previous_scope;
    }
    pub fn SetDisplayLockRenderAffectingState(
        &mut self,
        element: usize,
        state: DisplayLockRenderAffectingState,
        flag: bool,
    ) {
        let (_, change) = self.ChangeDisplayLock(element, |context, env| {
            context.SetRenderState(state, flag, env)
        });
        if change.phases_changed {
            self.RecordDisplayLockInputChange(element, change.lock_changed);
        }
    }
    pub fn SetDisplayLockLifecycleInputs(&mut self, inputs: DisplayLockLifecycleInputs) {
        let old = self.display_lock_document_state.borrow().inputs;
        if old == inputs {
            return;
        }
        self.display_lock_document_state.get_mut().inputs = inputs;
        let contexts: Vec<_> = self
            .display_lock_document_state
            .get_mut()
            .contexts
            .iter()
            .copied()
            .collect();
        for element in contexts {
            let env = self.DisplayLockEnvironment(element);
            let old_env = Environment {
                connected_to_view: old.has_view && self.IsConnectedToDocument(element),
                screen_reader_active: old.screen_reader_active,
                skipped_container_recalc: old.skipped_container_recalc,
                ..env
            };
            let changed = {
                let mut context = self.EnsureDisplayLockContext(element);
                if old.has_view != inputs.has_view && inputs.has_view {
                    context.pending_subtree_checks = true;
                }
                (
                    context.ShouldStyleChildren(old_env),
                    context.ContentLockState(old_env),
                ) != (
                    context.ShouldStyleChildren(env),
                    context.ContentLockState(env),
                )
            };
            if changed {
                self.RecordDisplayLockInputChange(element, true);
            }
            if old.has_view != inputs.has_view {
                // ConnectedToView changed: UpdateActivationObservationIfNeeded
                // observes 'auto' only while connected to a view
                // (display_lock_context.cc:199-201). Chromium's Document has
                // its View before its first style recalc; Rechrom installs
                // the frame view on a Document that may already be styled.
                let (observation, change) = self.ChangeDisplayLock(element, |context, env| {
                    context.UpdateActivationObservationIfNeeded(env)
                });
                self.QueueDisplayLockActivationObservation(element, observation);
                if change.phases_changed {
                    self.RecordDisplayLockInputChange(element, change.lock_changed);
                }
            }
        }
    }
    /// Document::View() gaining or losing its frame's LocalFrameView, which
    /// DisplayLockContext::ConnectedToView reads (display_lock_context.cc:
    /// 1098-1100). Without a view no context marks style, layout or
    /// pre-paint dirty, not even inside a forced update scope.
    pub fn SetDisplayLockDocumentHasView(&mut self, has_view: bool) {
        let inputs = DisplayLockLifecycleInputs {
            has_view,
            ..self.display_lock_document_state.borrow().inputs
        };
        self.SetDisplayLockLifecycleInputs(inputs);
    }
    pub fn StartForcedActivatableDisplayLocks(&mut self) {
        let state = self.display_lock_document_state.get_mut();
        state.forced_activatable_count = state
            .forced_activatable_count
            .checked_add(1)
            .expect("forced display-lock count overflow");
        if state.forced_activatable_count != 1 {
            return;
        }
        let contexts: Vec<_> = state.contexts.iter().copied().collect();
        for element in contexts {
            if self.arena[element]
                .GetDisplayLockContext()
                .is_some_and(|context| {
                    context.is_locked && context.IsActivatable(DisplayLockActivationReason::Any)
                })
            {
                self.RecordDisplayLockInputChange(element, true);
            }
        }
    }
    pub fn EndForcedActivatableDisplayLocks(&mut self) {
        let state = self.display_lock_document_state.get_mut();
        state.forced_activatable_count = state
            .forced_activatable_count
            .checked_sub(1)
            .expect("forced display-lock count underflow");
        if state.forced_activatable_count != 0 {
            return;
        }
        let contexts: Vec<_> = state.contexts.iter().copied().collect();
        for element in contexts {
            if self.arena[element]
                .GetDisplayLockContext()
                .is_some_and(|context| {
                    context.is_locked && context.IsActivatable(DisplayLockActivationReason::Any)
                })
            {
                self.RecordDisplayLockInputChange(element, false);
            }
        }
    }
    pub fn UpgradeDisplayLockForcedScope(
        &mut self,
        element: usize,
        old: DisplayLockForcedPhase,
        new: DisplayLockForcedPhase,
    ) {
        assert!(old < new);
        let can_dirty_style = !self
            .EnsureDisplayLockContext(element)
            .set_requested_state_scope
            && self.Lifecycle().GetState()
                != crate::document_lifecycle::LifecycleState::InStyleRecalc;
        // DisplayLockContext::UpgradeForcedScope (display_lock_context.cc:
        // 473-513): once forced, a locked element is marked so style, layout
        // and pre-paint can reach it, but each phase only through its
        // MarkFor*IfNeeded, which does nothing unless a previous lifecycle
        // actually left the element dirty (blocked). A forced scope over an
        // already updated locked subtree therefore dirties nothing.
        let ((locked, newly_style, newly_layout, newly_prepaint), _) =
            self.ChangeDisplayLock(element, |context, _| {
                let before = context.forced.clone();
                context.forced.end(old);
                context.forced.start(new);
                let newly = |phase: DisplayLockForcedPhase| !before.is_forced(phase) && context.forced.is_forced(phase);
                (
                    context.is_locked,
                    newly(DisplayLockForcedPhase::StyleAndLayoutTree),
                    newly(DisplayLockForcedPhase::Layout),
                    newly(DisplayLockForcedPhase::PrePaint),
                )
            });
        if !locked || !self.DisplayLockEnvironment(element).connected_to_view {
            return;
        }
        if can_dirty_style && newly_style {
            self.MarkDisplayLockForStyleRecalcIfNeeded(element);
        }
        if newly_layout {
            self.MarkDisplayLockForLayoutIfNeeded(element);
        }
        if newly_prepaint {
            // MarkAncestorsForPrePaintIfNeeded reads the LayoutObject's
            // pre-paint walk flags (display_lock_context.cc:719-742), which
            // the DOM-side context does not see; the pre-paint input stays
            // the element's layout and paint input.
            self.RecordDisplayLockLayoutInput(element);
        }
    }
    pub fn EndDisplayLockForcedScope(&mut self, element: usize, phase: DisplayLockForcedPhase) {
        if self.DisplayLockIsLocked(element) {
            self.display_lock_document_state
                .borrow_mut()
                .forced_effects
                .push_back(DisplayLockForcedEffect::RemoveAllPendingUpdates);
        }
        self.ChangeDisplayLock(element, |context, _| context.forced.end(phase));
    }
    pub fn CommitDisplayLockForActivation(
        &mut self,
        element: usize,
        reason: DisplayLockActivationReason,
    ) {
        let should = self.DisplayLockEnvironment(element).connected_to_view
            && self.arena[element]
                .GetDisplayLockContext()
                .is_some_and(|context| context.is_locked && context.IsActivatable(reason));
        if should {
            let (_, change) =
                self.ChangeDisplayLock(element, |context, _| context.CommitForActivation(reason));
            if change.phases_changed {
                self.RecordDisplayLockInputChange(element, change.lock_changed);
            }
        }
    }
    /// DisplayLockContext::NotifyIsIntersectingViewport /
    /// NotifyIsNotIntersectingViewport (display_lock_context.cc:413-466).
    /// Returns whether the notification changed what the context lets
    /// style, layout or paint process (it then dirtied the lifecycle).
    pub fn NotifyDisplayLockViewportIntersection(&mut self, element: usize, intersects: bool) -> bool {
        let nested = self.LockedAncestorPreventingPaintForEditing(element);
        let (_, change) = self.ChangeDisplayLock(element, |context, env| {
            context.had_viewport_notification = true;
            if intersects {
                context.needs_deferred_not_intersecting_signal = false;
                if env.connected_to_view {
                    context.SetRenderState(
                        DisplayLockRenderAffectingState::IntersectsViewport,
                        true,
                        env,
                    );
                }
            } else if !context.is_locked {
                context.needs_deferred_not_intersecting_signal = env.connected_to_view && nested;
                if env.connected_to_view && !nested {
                    context.SetRenderState(
                        DisplayLockRenderAffectingState::IntersectsViewport,
                        false,
                        env,
                    );
                }
            }
        });
        if change.phases_changed {
            self.RecordDisplayLockInputChange(element, change.lock_changed);
        }
        change.phases_changed
    }
    /// DisplayLockContext::WillStartLifecycleUpdate (display_lock_context.cc:
    /// 879-933) for every context registered for lifecycle notifications,
    /// called by LocalFrameView::UpdateLifecyclePhases (local_frame_view.cc:
    /// 2374-2383).
    pub fn WillStartDisplayLockLifecycleUpdate(&mut self) {
        let contexts: Vec<_> = self
            .display_lock_document_state
            .get_mut()
            .contexts
            .iter()
            .copied()
            .collect();
        for element in contexts {
            let work = self.arena[element]
                .GetDisplayLockContext()
                .map(|context| {
                    (
                        context.needs_deferred_not_intersecting_signal,
                        context.pending_subtree_checks,
                        context.pending_top_layer_check,
                        context.NeedsLifecycleNotifications(),
                    )
                });
            let Some((deferred, subtree, top, true)) = work else {
                continue;
            };
            if deferred {
                self.NotifyDisplayLockViewportIntersection(element, false);
            }
            let focus = subtree.then(|| self.DisplayLockSubtreeHasFocus(element));
            let top_layer = (subtree || top).then(|| self.DisplayLockSubtreeHasTopLayer(element));
            let (_, change) = self.ChangeDisplayLock(element, |context, env| {
                // Source counts down its keep-unlocked state before subtree checks.
                if context.keep_unlocked_count != 0 {
                    context.keep_unlocked_count -= 1;
                    if context.keep_unlocked_count == 0 {
                        context.auto_unlocked_until_lifecycle = false;
                        context.RecomputeLockedState();
                    }
                } else {
                    debug_assert!(!context.auto_unlocked_until_lifecycle);
                }
                if let Some(flag) = top_layer {
                    if env.connected_to_view {
                        context.pending_clear_top_layer = !flag;
                        if flag {
                            context.SetRenderState(
                                DisplayLockRenderAffectingState::SubtreeHasTopLayerElement,
                                true,
                                env,
                            );
                        }
                    }
                    context.pending_top_layer_check = false;
                }
                if let Some(flag) = focus {
                    context.SetRenderState(
                        DisplayLockRenderAffectingState::SubtreeHasFocus,
                        flag,
                        env,
                    );
                    // Selection notifications are delivered to the same retained
                    // context by the canonical FrameSelection owner.
                    context.pending_subtree_checks = false;
                }
                if context.pending_clear_top_layer {
                    context.SetRenderState(
                        DisplayLockRenderAffectingState::SubtreeHasTopLayerElement,
                        false,
                        env,
                    );
                    context.pending_clear_top_layer = false;
                }
            });
            if change.phases_changed {
                self.RecordDisplayLockInputChange(element, change.lock_changed);
            }
        }
    }
    /// DisplayLockContext::DidLayoutChildren (display_lock_context.cc:
    /// 365-374), from LayoutBox::UpdateAfterLayout when the children were
    /// laid out. Layout calls it under its Document lease, so it changes only
    /// the context's own cell. No scroll offset is stashed in Rechrom, so
    /// RestoreScrollOffsetIfStashed has nothing to restore.
    pub fn DidLayoutDisplayLockChildren(&self, element: usize) {
        if let Some(mut context) = self.arena[element].GetDisplayLockContextMut() {
            context.child_layout_was_blocked = false;
            context.layout_object_needs_layout = false;
            context.had_lifecycle_since_unlock = true;
        }
    }
    /// LayoutObject::ClearNeedsLayoutWithoutPaintInvalidation's blocked
    /// branch (layout_object.h:4139-4150): `children_need_layout` false is
    /// DisplayLockContext::NotifyChildLayoutWasBlocked
    /// (display_lock_context.h:200); true means the child dirty bits stayed,
    /// so the LayoutObject still NeedsLayout().
    pub fn NotifyDisplayLockChildLayoutWasBlocked(&self, element: usize, children_need_layout: bool) {
        if let Some(mut context) = self.arena[element].GetDisplayLockContextMut() {
            if children_need_layout {
                context.layout_object_needs_layout = true;
            } else {
                context.child_layout_was_blocked = true;
            }
        }
    }
    /// DisplayLockContext::IsElementDirtyForStyleRecalc (display_lock_context.
    /// cc:804-816). Rechrom's style recalc consumes every recorded change and
    /// never stops a StyleRecalcChange at a locked element, so
    /// `blocked_child_recalc_change_` is always empty; the element's own and
    /// child dirty bits and the top-layer term remain.
    fn IsDisplayLockElementDirtyForStyleRecalc(&self, element: usize) -> bool {
        self.DirtyForStyleRecalc(element)
            || self.style_state.child_needs_style_recalc.contains(&element)
            || self.arena[element]
                .GetDisplayLockContext()
                .is_some_and(|context| context.subtree_has_top_layer)
    }
    /// DisplayLockContext::IsElementDirtyForLayout (display_lock_context.cc:
    /// 818-824): the element has a LayoutObject that still NeedsLayout() or
    /// whose child layout was blocked. No scroll offset is stashed.
    fn IsDisplayLockElementDirtyForLayout(&self, element: usize) -> bool {
        self.arena[element]
            .GetDisplayLockContext()
            .is_some_and(|context| context.child_layout_was_blocked || context.layout_object_needs_layout)
    }
    /// DisplayLockContext::MarkForStyleRecalcIfNeeded (display_lock_context.
    /// cc:634-664): only an element that is dirty for style recalc is marked,
    /// with the top-layer elements that have no computed style.
    fn MarkDisplayLockForStyleRecalcIfNeeded(&mut self, element: usize) -> bool {
        if !self.IsDisplayLockElementDirtyForStyleRecalc(element) {
            return false;
        }
        self.RecordStyleChange(crate::style_state::StyleChange::Node(element));
        let unstyled_top_layer: Vec<usize> = self
            .top_layer_elements
            .iter()
            .filter_map(|id| self.FindNodeById(*id))
            .filter(|&top| self.ResolvedStyleFor(top).is_none())
            .collect();
        for top in unstyled_top_layer {
            self.RecordStyleChange(crate::style_state::StyleChange::Node(top));
        }
        true
    }
    /// DisplayLockContext::MarkForLayoutIfNeeded (display_lock_context.cc:
    /// 666-717): only an element dirty for layout is marked. Chromium sets
    /// child-needs-layout or marks the container chain on the LayoutObject;
    /// here the Element's layout input reaches it through the next layout
    /// tree update (LayoutTreeUpdate::UpdateFromElement), which marks the
    /// object and its container chain. `child_layout_was_blocked_` is
    /// consumed as Chromium consumes it; the NeedsLayout term clears when the
    /// children are laid out (DidLayoutChildren).
    fn MarkDisplayLockForLayoutIfNeeded(&mut self, element: usize) -> bool {
        if !self.IsDisplayLockElementDirtyForLayout(element) {
            return false;
        }
        if let Some(mut context) = self.arena[element].GetDisplayLockContextMut() {
            context.child_layout_was_blocked = false;
        }
        self.RecordDisplayLockLayoutInput(element);
        true
    }
    pub fn SetDisplayLockHiddenUntilFound(&mut self, element: usize, flag: bool) {
        if flag || self.arena[element].HasDisplayLockContext() {
            self.EnsureDisplayLockContext(element).is_hidden_until_found = flag;
        }
    }
    pub(super) fn DisplayLockElementDisconnected(&mut self, element: usize) {
        if self.arena[element].HasDisplayLockContext() {
            self.SetDisplayLockRequestedState(element, EContentVisibility::kVisible);
        }
    }
}

impl PersistentDocument {
    // Source: display_lock_context.cc:1021-1095. Dynamic class identity comes
    // from Node's allocation owner; this never guesses lock state from a tag.
    fn DisplayLockStyleRequiresForceUnlock(&self, element: usize, style: &ComputedStyle) -> bool {
        use style_values::EDisplay;
        if style.Display() == EDisplay::kContents
            || !style.ContainsStyle()
            || !style.ContainsLayout()
        {
            return true;
        }
        match &self.arena[element].class {
            DOMNodeClass::HTMLObjectElement(owner) => {
                if !owner.UseFallbackContent() {
                    return false;
                }
            }
            DOMNodeClass::HTMLImageElement
            | DOMNodeClass::HTMLCanvasElement
            | DOMNodeClass::HTMLInputElement
            | DOMNodeClass::MediaControlInput { .. }
            | DOMNodeClass::HTMLSelectElement(_)
            | DOMNodeClass::HTMLTextAreaElement
            | DOMNodeClass::HTMLButtonElement(_)
            | DOMNodeClass::HTMLFieldSetElement
            | DOMNodeClass::HTMLProgressElement
            | DOMNodeClass::HTMLMeterElement
            | DOMNodeClass::HTMLMediaElement { .. }
            | DOMNodeClass::HTMLFrameElementBase => return false,
            _ if self.arena[element].namespace == DOMNamespace::kSVG => return false,
            _ => {}
        }
        (style.IsDisplayTableType() && style.Display() != EDisplay::kTableCell)
            || style.Display() == EDisplay::kRubyText
            || style.IsNonAtomicInlineDisplayType()
    }
    pub fn DisplayLockDidStyleSelf(&self, element: usize) {
        if !self.arena[element].HasDisplayLockContext() {
            return;
        }
        let style = self
            .ResolvedStyleFor(element)
            .and_then(|style| unsafe { style.computed_style_owner.Get().as_ref() });
        let force_unlock =
            style.is_some_and(|style| self.DisplayLockStyleRequiresForceUnlock(element, style));
        let (observation, _) = self.ChangeDisplayLock(element, |context, env| {
            if style.is_none() {
                return context.SetRequestedState(EContentVisibility::kVisible, env);
            }
            if force_unlock {
                if context.is_locked {
                    context.is_locked = false;
                    context.had_lifecycle_since_unlock = false;
                    return context.SetRequestedState(EContentVisibility::kVisible, env);
                }
                return None;
            }
            if !context.is_locked && context.state != EContentVisibility::kVisible {
                // display_lock_context.cc:344-347.
                let observation = context.UpdateActivationObservationIfNeeded(env);
                context.RecomputeLockedState();
                return observation;
            }
            None
        });
        self.QueueDisplayLockActivationObservation(element, observation);
    }
    /// DisplayLockDocumentState::Register/UnregisterDisplayLockActivationObservation
    /// (display_lock_document_state.cc:100-108) for `element`.
    fn QueueDisplayLockActivationObservation(&self, element: usize, observation: Option<bool>) {
        if let Some(observe) = observation {
            let id = self.arena[element].id;
            self.display_lock_document_state
                .borrow_mut()
                .activation_observation_changes
                .push((id, observe));
        }
    }
    /// The observation changes since the frame view last took them, in
    /// call order: (node id, observe).
    pub fn TakeDisplayLockActivationObservationChanges(&mut self) -> Vec<(u64, bool)> {
        std::mem::take(
            &mut self
                .display_lock_document_state
                .get_mut()
                .activation_observation_changes,
        )
    }
    /// DisplayLockDocumentState::intersection_observer_.
    pub fn DisplayLockActivationObserver(
        &self,
    ) -> Option<std::rc::Rc<intersection_observer::IntersectionObserver>> {
        self.display_lock_document_state
            .borrow()
            .activation_observer
            .0
            .clone()
    }
    /// DisplayLockDocumentState::EnsureIntersectionObserver's assignment
    /// (display_lock_document_state.cc:123-136).
    pub fn SetDisplayLockActivationObserver(
        &self,
        observer: std::rc::Rc<intersection_observer::IntersectionObserver>,
    ) {
        self.display_lock_document_state
            .borrow_mut()
            .activation_observer = DisplayLockActivationObserver(Some(observer));
    }
    /// DisplayLockContext::HadAnyViewportIntersectionNotifications
    /// (display_lock_context.h). `None` when `element` has no context.
    pub fn DisplayLockHadAnyViewportIntersectionNotifications(&self, element: usize) -> Option<bool> {
        self.arena[element]
            .GetDisplayLockContext()
            .map(|context| context.had_viewport_notification)
    }
    pub(super) fn RefreshDisplayLockFocusAncestors(&mut self, node: usize) {
        let mut current = Some(node);
        while let Some(element) = current {
            current = self.FlatTreeParent(element);
            if !self.arena[element].HasDisplayLockContext() {
                continue;
            }
            let flag = self.DisplayLockSubtreeHasFocus(element);
            self.SetDisplayLockRenderAffectingState(
                element,
                DisplayLockRenderAffectingState::SubtreeHasFocus,
                flag,
            );
        }
    }
    pub(super) fn NotifyDisplayLockTopLayerAdded(&mut self, node: usize) {
        let mut current = Some(node);
        while let Some(element) = current {
            current = self.FlatTreeParent(element);
            if let Some(mut context) = self.arena[element].GetDisplayLockContextMut() {
                context.pending_clear_top_layer = false;
            } else {
                continue;
            }
            self.SetDisplayLockRenderAffectingState(
                element,
                DisplayLockRenderAffectingState::SubtreeHasTopLayerElement,
                true,
            );
        }
    }
    pub(super) fn ScheduleDisplayLockTopLayerCheck(&mut self, node: usize) {
        let mut current = Some(node);
        while let Some(element) = current {
            current = self.FlatTreeParent(element);
            if let Some(mut context) = self.arena[element].GetDisplayLockContextMut() {
                context.pending_top_layer_check = true;
            }
        }
    }
    pub(super) fn DisplayLockElementConnected(&self, element: usize) {
        // Called within the existing shadow-including node insertion walk.
        // Source ElementConnected defers focus/selection/top-layer checks.
        if let Some(mut context) = self.arena[element].GetDisplayLockContextMut() {
            context.pending_subtree_checks = true;
        }
    }
}

#[derive(Clone, Copy)]
struct DisplayLockChange {
    phases_changed: bool,
    lock_changed: bool,
}
impl DisplayLockContext {
    fn NeedsLifecycleNotifications(&self) -> bool {
        self.needs_deferred_not_intersecting_signal
            || self.auto_unlocked_until_lifecycle
            || self.pending_subtree_checks
            || self.pending_clear_top_layer
            || self.pending_top_layer_check
    }
}
impl PersistentDocument {
    fn ChangeDisplayLock<R>(
        &self,
        element: usize,
        update: impl FnOnce(&mut DisplayLockContext, Environment) -> R,
    ) -> (R, DisplayLockChange) {
        let env = self.DisplayLockEnvironment(element);
        let (result, old_locked, old_blocking, new_locked, new_blocking, phases_changed) = {
            let mut context = self.EnsureDisplayLockContext(element);
            let old_locked = context.is_locked;
            let old_blocking = old_locked && context.activation_mask == 0;
            let before = (
                context.ShouldStyleChildren(env),
                context.ContentLockState(env),
            );
            let result = update(&mut context, env);
            let after = (
                context.ShouldStyleChildren(env),
                context.ContentLockState(env),
            );
            (
                result,
                old_locked,
                old_blocking,
                context.is_locked,
                context.is_locked && context.activation_mask == 0,
                before != after,
            )
        };
        let mut state = self.display_lock_document_state.borrow_mut();
        fn adjust(count: &mut u32, was: bool, now: bool) {
            if was != now {
                if now {
                    *count = count.checked_add(1).expect("display-lock count overflow");
                } else {
                    *count = count.checked_sub(1).expect("display-lock count underflow");
                }
            }
        }
        adjust(&mut state.locked_count, old_locked, new_locked);
        adjust(
            &mut state.blocking_all_activation_count,
            old_blocking,
            new_blocking,
        );
        (
            result,
            DisplayLockChange {
                phases_changed,
                lock_changed: old_locked != new_locked,
            },
        )
    }
    pub fn DisplayLockLockedCount(&self) -> u32 {
        self.display_lock_document_state.borrow().locked_count
    }
    pub fn DisplayLockNeedsLifecycleUpdate(&self) -> bool {
        self.display_lock_document_state
            .borrow()
            .contexts
            .iter()
            .any(|&element| {
                self.arena[element]
                    .GetDisplayLockContext()
                    .is_some_and(|context| context.NeedsLifecycleNotifications())
            })
    }
    pub fn DisplayLockRequestedState(&self, element: usize) -> Option<EContentVisibility> {
        self.arena[element]
            .GetDisplayLockContext()
            .map(|context| context.state)
    }
    pub fn DisplayLockIsLocked(&self, element: usize) -> bool {
        self.arena[element]
            .GetDisplayLockContext()
            .is_some_and(|context| context.is_locked)
    }
    pub fn DisplayLockShouldStyleChildren(&self, element: usize) -> bool {
        self.arena[element]
            .GetDisplayLockContext()
            .is_none_or(|context| context.ShouldStyleChildren(self.DisplayLockEnvironment(element)))
    }
    pub fn DisplayLockShouldPrePaintChildren(&self, element: usize) -> bool {
        self.arena[element]
            .GetDisplayLockContext()
            .is_none_or(|context| {
                context.ShouldPrePaintChildren(self.DisplayLockEnvironment(element))
            })
    }
}

impl PersistentDocument {
    pub fn DisplayLockShouldCommitForActivation(
        &self,
        element: usize,
        reason: DisplayLockActivationReason,
    ) -> bool {
        self.arena[element]
            .GetDisplayLockContext()
            .is_some_and(|context| context.is_locked && context.IsActivatable(reason))
    }
    pub fn DisplayLockShouldPaintChildren(&self, element: usize) -> bool {
        self.arena[element]
            .GetDisplayLockContext()
            .is_none_or(|context| context.ShouldPaintChildren())
    }
    pub fn DisplayLockBlockingAllActivationCount(&self) -> u32 {
        self.display_lock_document_state
            .borrow()
            .blocking_all_activation_count
    }
}

impl PersistentDocument {
    pub fn NotifyDisplayLockSubtreeGainedSelection(&mut self, element: usize) {
        if self.arena[element].HasDisplayLockContext() {
            self.SetDisplayLockRenderAffectingState(
                element,
                DisplayLockRenderAffectingState::SubtreeHasSelection,
                true,
            );
        }
    }
    pub fn NotifyDisplayLockSubtreeLostSelection(&mut self, element: usize) {
        if self.arena[element].HasDisplayLockContext() {
            self.SetDisplayLockRenderAffectingState(
                element,
                DisplayLockRenderAffectingState::SubtreeHasSelection,
                false,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ordinary_traversal_does_not_install_a_display_lock() {
        let mut doc = PersistentDocument::new();
        let node = doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        doc.SetDisplayLockHiddenUntilFound(node, false);
        doc.DisplayLockElementConnected(node);
        doc.ScheduleDisplayLockTopLayerCheck(node);
        doc.NotifyDisplayLockChildLayoutWasBlocked(node, true);
        doc.DidLayoutDisplayLockChildren(node);
        assert!(doc.DisplayLockContentState(node).is_none());
        assert!(doc.DisplayLockShouldStyleChildren(node));
        assert!(doc.DisplayLockShouldLayoutChildren(node));
        assert!(doc.DisplayLockShouldPrePaintChildren(node));
        assert!(doc.DisplayLockShouldPaintChildren(node));
        assert!(doc.DisplayLockSelectionAncestors(node).is_empty());
        assert!(!doc.IsDetailsSlotElement(node));
        doc.DisplayLockElementDisconnected(node);
        assert!(!doc.Node(node).HasDisplayLockContext());
        assert_eq!(doc.DisplayLockCount(), 0);
    }

    #[test]
    fn display_lock_context_survives_unlock_and_node_copies_are_independent() {
        let mut doc = PersistentDocument::new();
        let node = doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        doc.SetDisplayLockHiddenUntilFound(node, true);
        doc.SetDisplayLockRequestedState(node, EContentVisibility::kHidden);
        let snapshot = doc.Node(node).clone();
        let original = std::ptr::from_ref(&*doc.Node(node).GetDisplayLockContext().unwrap());
        doc.DisplayLockElementDisconnected(node);
        assert_eq!(doc.DisplayLockLockedCount(), 0);
        assert!(snapshot.GetDisplayLockContext().unwrap().is_locked);
        assert!(!doc.DisplayLockIsLocked(node));
        doc.DisplayLockElementConnected(node);
        doc.SetDisplayLockRequestedState(node, EContentVisibility::kHidden);
        assert!(doc.DisplayLockIsActivatable(node, DisplayLockActivationReason::FindInPage));
        assert_eq!(doc.DisplayLockCount(), 1);
        assert_eq!(doc.DisplayLockLockedCount(), 1);
        let current = doc.Node(node).GetDisplayLockContext().unwrap();
        assert!(std::ptr::eq(original, &*current));
        assert!(current.pending_subtree_checks);
    }

    #[test]
    fn a_scope_started_before_the_first_lock_forces_layout_but_not_paint() {
        let mut doc = PersistentDocument::new();
        let node = doc.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        let scope = doc.BeginNodeDisplayLockForcedScope(
            Some(node), DisplayLockForcedPhase::Layout, true, false, false, false,
        );
        assert_eq!(doc.DisplayLockCount(), 0);
        doc.SetDisplayLockRequestedState(node, EContentVisibility::kHidden);
        assert!(doc.DisplayLockShouldLayoutChildren(node));
        assert!(!doc.DisplayLockShouldPaintChildren(node));
        doc.EndDisplayLockForcedUpdate(scope);
        assert!(!doc.DisplayLockShouldLayoutChildren(node));
        assert_eq!(doc.DisplayLockCount(), 1);
    }

    #[test]
    fn selection_activation_and_nested_forcing_keep_paint_locked() {
        // Source hidden details locks permit find-in-page, not selection.
        let mut context = DisplayLockContext {
            is_details_slot_element: true,
            ..Default::default()
        };
        let env = Environment {
            connected_to_view: true,
            forced_activatable: false,
            screen_reader_active: false,
            skipped_container_recalc: false,
        };
        assert_eq!(context.SetRequestedState(EContentVisibility::kHidden, env), None);
        assert!(context.IsActivatable(DisplayLockActivationReason::FindInPage));
        assert!(!context.IsActivatable(DisplayLockActivationReason::Selection));
        assert!(!context.ShouldLayoutChildren(env));
        context.forced.start(DisplayLockForcedPhase::Layout);
        context.forced.start(DisplayLockForcedPhase::PrePaint);
        assert!(context.ShouldPrePaintChildren(env));
        context.forced.end(DisplayLockForcedPhase::PrePaint);
        assert!(context.ShouldLayoutChildren(env));
        assert!(!context.ShouldPrePaintChildren(env));
        assert!(!context.ShouldPaintChildren());
        context.forced.end(DisplayLockForcedPhase::Layout);
        assert!(!context.ShouldLayoutChildren(env));
    }
    #[test]
    fn disconnected_inclusive_query_checks_own_lock_first() {
        let mut document = PersistentDocument::new();
        let element = document.CreateElementDefault(DOMNamespace::kHTML, "div".into());
        document.SetDisplayLockRequestedState(element, EContentVisibility::kHidden);
        assert!(document.LockedInclusiveAncestorPreventingLayoutForEditing(element));
        assert!(!document.LockedAncestorPreventingPaintForEditing(element));
        assert_eq!(document.DisplayLockLockedCount(), 1);
        document.SetDisplayLockRequestedState(element, EContentVisibility::kVisible);
        assert_eq!(document.DisplayLockLockedCount(), 0);
    }
}

impl PersistentDocument {
    // DisplayLockUtilities::LockedInclusiveAncestorPreventingPaint,
    // display_lock_utilities.cc:523-529. Same context and flat ancestry owner.
    pub fn LockedInclusiveAncestorPreventingPaintForEditing(&self, node: usize) -> bool {
        if !self.IsConnectedToDocument(node)
            || self.ShadowHost(node).is_some()
            || self.DisplayLockLockedCount() == 0
        {
            return false;
        }
        !self.DisplayLockShouldPaintChildren(node)
            || self.LockedAncestorPreventingPaintForEditing(node)
    }
}

impl PersistentDocument {
    /// DisplayLockUtilities::ElementLostFocus/ElementGainedFocus, cc:692-726;
    /// DisplayLockContext::NotifySubtreeLost/GainedFocus, cc:1102-1108.
    /// Canonical DOM nodes currently represent ordinary Elements and UA shadow
    /// descendants. Generated scroll-marker pseudo nodes have no DOM arena
    /// identity and cannot enter this source path through a synthetic alias.
    pub fn NotifyDisplayLockFocusChanged(&mut self, element: usize, focused: bool) {
        if self
            .display_lock_document_state
            .borrow()
            .contexts
            .is_empty()
        {
            return;
        }
        let mut ancestor = Some(element);
        while let Some(node) = ancestor {
            ancestor = self.FlatTreeParent(node);
            if self.arena[node].HasDisplayLockContext() {
                self.SetDisplayLockRenderAffectingState(
                    node,
                    DisplayLockRenderAffectingState::SubtreeHasFocus,
                    focused,
                );
            }
        }
    }
    /// Element::ActivateDisplayLockIfNeeded, element.cc:9205-9236. Collect the
    /// native contexts before committing any, so a non-activatable ancestor
    /// prevents every activation in this transaction.
    pub fn ActivateDisplayLockForFocus(&mut self, element: usize, script_focus: bool) -> bool {
        self.ActivateDisplayLockIfNeeded(
            element,
            if script_focus {
                DisplayLockActivationReason::ScriptFocus
            } else {
                DisplayLockActivationReason::UserFocus
            },
        )
    }
    pub fn ActivateDisplayLockIfNeeded(
        &mut self,
        element: usize,
        reason: DisplayLockActivationReason,
    ) -> bool {
        {
            let document = self.display_lock_document_state.borrow();
            if document.locked_count == document.blocking_all_activation_count {
                return false;
            }
        }
        let mut targets = Vec::new();
        let mut ancestor = Some(element);
        while let Some(node) = ancestor {
            ancestor = self.FlatTreeParent(node);
            if let Some(context) = self.arena[node].GetDisplayLockContext() {
                if context.is_locked && !context.IsActivatable(reason) {
                    return false;
                }
                targets.push(node);
            }
        }
        let mut activated = false;
        for target in targets {
            if self.DisplayLockShouldCommitForActivation(target, reason) {
                activated = true;
                self.CommitDisplayLockForActivation(target, reason);
            }
        }
        activated
    }
}

impl PersistentDocument {
    /// DisplayLockDocumentState.cc:191-193.
    pub fn DisplayLockHasActivatableLocks(&self) -> bool {
        let state = self.display_lock_document_state.borrow();
        state.locked_count != state.blocking_all_activation_count
    }
    /// DisplayLockUtilities.cc:268-295. The editing owner supplies the exact
    /// EnclosingBlock(kCanCrossEditingBoundary), and DOM owns this ancestor walk.
    pub fn DisplayLockNeedsActivationForFindInPage(&self, enclosing_block: usize) -> bool {
        if !self.DisplayLockHasActivatableLocks() {
            return false;
        }
        let mut ancestor = Some(enclosing_block);
        while let Some(node) = ancestor {
            if self
                .DisplayLockShouldCommitForActivation(node, DisplayLockActivationReason::FindInPage)
            {
                return true;
            }
            ancestor = self.Node(node).Parent();
        }
        false
    }
}
