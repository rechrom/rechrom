//! Retained ScrollMarkerGroupData: owned by a ScrollMarkerGroupPseudoElement
//! (scroll_marker_group_data_) or, for `scroll-target-group`, by the scope
//! root element (Element::EnsureScrollTargetGroupData, element.cc:13930-13959).
//! Chromium 6c1d401fcca5e1b0030563a90c2f2bba168e0c15:
//! core/dom/scroll_marker_group_data.h:17-191; .cc:127-448,616-695;
//! core/dom/scroll_marker_group_pseudo_element.cc:47-52,145-219;
//! core/dom/scroll_marker_pseudo_element.cc:116-164.
use foundation::StableSort;
use super::*;
use layout_style::style::computed_style_constants::PseudoId;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum DOMScrollMarkerInvalidation {
    #[default]
    Clean,
    NeedsActiveMarkerUpdate,
    NeedsFullUpdate,
}

/// Small read-only projection of the one retained DOM owner. In particular,
/// pending is not selected until the source post-layout snapshot applies it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DOMScrollMarkerGroupState {
    pub selected: Option<u64>,
    pub pending_selected: Option<u64>,
    pub selected_is_pinned: bool,
    pub apply_snap_alignment: bool,
    pub invalidation: DOMScrollMarkerInvalidation,
}

/// The DOM side of one ::scroll-marker's activation, by node id
/// (ScrollMarkerPseudoElement::DefaultEventHandler, scroll_marker_pseudo_
/// element.cc:58-114; ScrollMarkerGroupPseudoElement::ActivateScrollMarker /
/// ActivateNextScrollMarker / ActivatePrevScrollMarker,
/// scroll_marker_group_pseudo_element.cc:82-143).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScrollMarkerActivationFacts {
    /// The marker's ScrollMarkerGroupPseudoElement.
    pub group_id: u64,
    /// scroll_marker_group_->parentElement(): the scroller whose writing
    /// direction maps the arrow keys.
    pub group_parent_id: u64,
    /// The group's UltimateOriginatingElement: the scroll container a marker
    /// activation scrolls up to.
    pub group_origin_id: u64,
    /// The marker's UltimateOriginatingElement: its scroll target.
    pub marker_origin_id: u64,
    /// scroll_marker->parentElement(), whose style aligns the scroll
    /// (CreateScrollIntoViewParamsForScrollMarkerTarget).
    pub marker_parent_id: u64,
    /// FindNextScrollMarker / FindPreviousScrollMarker of the group's
    /// Selected() marker.
    pub next_marker_id: Option<u64>,
    pub previous_marker_id: Option<u64>,
}

#[derive(Clone, Debug, Default)]
pub(super) struct ScrollMarkerGroupData {
    // https://drafts.csswg.org/css-overflow-5/#scroll-marker-grouping: the
    // ::scroll-marker pseudo-elements or <a> elements of the group.
    focus_group: Vec<usize>,
    selected: Option<usize>,
    pending_selected: Option<usize>,
    selected_is_pinned: bool,
    apply_snap_alignment: bool,
    invalidation: DOMScrollMarkerInvalidation,
    needs_scrollers_map_update: bool,
}
impl ScrollMarkerGroupData {
    // source scroll_marker_group_data.cc:437-444.
    fn SetPendingSelectedMarker(&mut self, marker: Option<usize>, apply_snap_alignment: bool) {
        self.invalidation = self
            .invalidation
            .max(DOMScrollMarkerInvalidation::NeedsActiveMarkerUpdate);
        self.pending_selected = marker;
        self.apply_snap_alignment = apply_snap_alignment;
    }
    // source scroll_marker_group_data.cc:424-435.
    fn MaybeSetPendingSelectedMarker(&mut self, marker: Option<usize>, apply_snap_alignment: bool) {
        if !self.selected_is_pinned {
            self.SetPendingSelectedMarker(marker, apply_snap_alignment);
        }
    }
}

/// ScrollMarkerChooser (scroll_marker_group_data.h:17-83, .cc:127-296) over
/// one axis of one scroll container. The geometry is Layout's: the caller
/// supplies the ScrollableArea's minimum / maximum offset, scrollport length
/// and GetScrollOffsetForScrollMarkerUpdate along the axis.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollMarkerChooserAxis {
    pub min_position: f32,
    pub max_position: f32,
    /// VisibleWidth() / VisibleHeight() along the axis.
    pub scrollport_length: f32,
    pub intended_position: f32,
}

/// kScrollMarkerSelectionReserveRatio, scroll_marker_group_data.h:17.
#[allow(non_upper_case_globals)]
pub const kScrollMarkerSelectionReserveRatio: f32 = 1.0 / 8.0;

/// ScrollMarkerChooser::Choose. `candidates` pairs each candidate marker
/// with GetScrollTargetPosition (None when its target has no LayoutObject);
/// candidate order is the caller's candidate order.
pub fn ChooseScrollMarkers(
    axis: ScrollMarkerChooserAxis,
    candidates: &[(usize, Option<f64>)],
) -> Vec<usize> {
    if axis.min_position == axis.max_position {
        return candidates.iter().map(|(marker, _)| *marker).collect();
    }
    let min_position = f64::from(axis.min_position);
    let max_position = f64::from(axis.max_position);
    // ComputeTargetPositions, cc:135-202.
    let distribute_range =
        f64::from(axis.scrollport_length * kScrollMarkerSelectionReserveRatio);
    let mut positions: Vec<(usize, f64)> = Vec::with_capacity(candidates.len());
    let mut before_targets = Vec::new();
    let mut after_targets = Vec::new();
    let mut min_candidate: Option<f64> = None;
    let mut max_candidate: Option<f64> = None;
    for &(marker, position) in candidates {
        let Some(position) = position else {
            continue;
        };
        if min_candidate.is_none_or(|min| position < min) {
            min_candidate = Some(position);
        }
        if max_candidate.is_none_or(|max| position > max) {
            max_candidate = Some(position);
        }
        if position < min_position + distribute_range {
            before_targets.push(positions.len());
        } else if position > max_position - distribute_range {
            after_targets.push(positions.len());
        }
        positions.push((marker, position));
    }
    let (Some(min_candidate), Some(max_candidate)) = (min_candidate, max_candidate) else {
        return Vec::new();
    };
    let before_range_start = min_position;
    for index in before_targets {
        let previous = positions[index].1;
        positions[index].1 = ((previous - min_candidate)
            / (before_range_start + distribute_range - min_candidate))
            * distribute_range
            + before_range_start;
    }
    let after_range_start = max_position - distribute_range;
    for index in after_targets {
        let previous = positions[index].1;
        positions[index].1 = ((previous - after_range_start)
            / (max_candidate - after_range_start))
            * distribute_range
            + after_range_start;
    }
    // ChooseInternal, cc:204-296.
    let nonnegative_range = max_position > 0.0;
    positions.stable_sort_by(|a, b| {
        let order = a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal);
        if nonnegative_range {
            order
        } else {
            order.reverse()
        }
    });
    let after_candidate_window = f64::from(axis.scrollport_length) / 2.0;
    let intended_position = f64::from(axis.intended_position).abs();
    let mut before_winners = Vec::new();
    let mut after_winners = Vec::new();
    let mut best_before: Option<f64> = None;
    let mut best_after: Option<f64> = None;
    for &(marker, position) in &positions {
        let position = position.abs();
        let Some(before) = best_before else {
            best_before = Some(position);
            before_winners.push(marker);
            continue;
        };
        if position <= intended_position {
            if position > before {
                best_before = Some(position);
                before_winners.clear();
                before_winners.push(marker);
            } else if position == before {
                before_winners.push(marker);
            }
        } else if position < intended_position + after_candidate_window {
            if best_after.is_none_or(|after| position < after) {
                best_after = Some(position);
                after_winners.clear();
                after_winners.push(marker);
            } else if best_after == Some(position) {
                after_winners.push(marker);
            }
        }
    }
    if let (Some(after), Some(before)) = (best_after, best_before) {
        if !after_winners.is_empty() && after - intended_position < intended_position - before {
            return after_winners;
        }
    }
    before_winners
}

/// ScrollMarkerGroupData::ChooseMarker, cc:450-485: the primary (block) axis
/// first, the secondary axis among a tie. `position` returns
/// GetScrollTargetPosition of a candidate along the requested axis
/// (`true` = y).
pub fn ChooseScrollMarker(
    horizontal_writing_mode: bool,
    x: ScrollMarkerChooserAxis,
    y: ScrollMarkerChooserAxis,
    candidates: &[usize],
    mut position: impl FnMut(usize, bool) -> Option<f64>,
) -> Option<usize> {
    fn with_positions(
        markers: &[usize],
        is_y: bool,
        position: &mut dyn FnMut(usize, bool) -> Option<f64>,
    ) -> Vec<(usize, Option<f64>)> {
        markers
            .iter()
            .map(|&marker| (marker, position(marker, is_y)))
            .collect()
    }
    let primary_is_y = horizontal_writing_mode;
    let primary = ChooseScrollMarkers(
        if primary_is_y { y } else { x },
        &with_positions(candidates, primary_is_y, &mut position),
    );
    if primary.len() == 1 {
        return primary.first().copied();
    }
    let secondary_candidates = if primary.is_empty() {
        candidates
    } else {
        &primary[..]
    };
    let secondary = ChooseScrollMarkers(
        if primary_is_y { x } else { y },
        &with_positions(secondary_candidates, !primary_is_y, &mut position),
    );
    secondary.last().copied()
}

/// The ScrollableArea facts one ScrollMarkerChooser reads for a scroller
/// (scroll_marker_group_data.h:28-46), with the writing mode that picks the
/// primary axis (ChooseMarker, cc:455-458).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollMarkerScrollerFacts {
    pub horizontal_writing_mode: bool,
    pub x: ScrollMarkerChooserAxis,
    pub y: ScrollMarkerChooserAxis,
}

// Kept: the LayoutObject / LayoutBox / ScrollableArea reads of
// ScrollMarkerGroupData::ChooseMarkerRecursively (scroll_marker_group_data.
// cc:83-125,450-614); impl in browser over the frame's LayoutEngine. The DOM
// sits below Layout, so Layout's facts reach the post-layout snapshot through
// this small read-only view, named by node id.
pub trait ScrollMarkerLayout {
    /// `node->GetLayoutObject() && node->GetLayoutObject()->IsScrollContainer()`.
    fn IsScrollContainer(&self, node_id: u64) -> bool;
    /// The chooser inputs of `node_id`'s ScrollableArea
    /// (scroller->GetLayoutBox()->GetScrollableArea()).
    fn Scroller(&self, node_id: u64) -> Option<ScrollMarkerScrollerFacts>;
    /// ScrollMarkerChooser::GetScrollTargetPosition for both axes (x, y):
    /// GetScrollOffsetToExpose of `target_id`'s box in `scroller_id`'s area.
    fn ScrollTargetOffset(&self, scroller_id: u64, target_id: u64) -> Option<(f64, f64)>;
}

impl PersistentDocument {
    /// BlockNode::PopulateScrollMarkerGroup (block_node.cc:1366-1405) as the
    /// LayoutTreeBuilder attached `group`'s box: the ::scroll-marker owners
    /// AttachScrollMarkers attached into it, in layout order. Recorded while
    /// the attach transaction borrows the Document; the focus groups take
    /// them in ApplyPendingScrollMarkerGroupPopulations.
    pub fn RecordScrollMarkerGroupPopulation(&self, group: usize, markers: Vec<usize>) {
        self.scroll_marker_group_populations
            .borrow_mut()
            .push((group, markers));
    }

    /// The focus-group half of PopulateScrollMarkerGroup: ClearFocusGroup,
    /// then ScrollMarkerPseudoElement::AttachLayoutTree's
    /// SetScrollMarkerGroup -> AddToFocusGroup for each attached marker
    /// (scroll_marker_pseudo_element.cc:116-125,229-236). A group laid out
    /// afresh selects again at the next snapshot (PaintLayerScrollableArea::
    /// UpdateAfterLayout -> UpdateScrollMarkers, paint_layer_scrollable_area.
    /// cc:1146,3662-3670).
    pub fn ApplyPendingScrollMarkerGroupPopulations(&mut self) {
        let populations = std::mem::take(&mut *self.scroll_marker_group_populations.borrow_mut());
        for (group, markers) in populations {
            if self.arena[group].scroll_marker_group_data.is_none() {
                continue;
            }
            self.ClearScrollMarkerFocusGroup(group);
            for marker in markers {
                if self
                    .PseudoElementFacts(marker)
                    .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker)
                {
                    self.AddToScrollMarkerFocusGroup(group, marker);
                }
            }
            self.UpdateSelectedScrollMarker(group);
        }
        // HTMLAnchorElement::AttachLayoutTree / DetachLayoutTree's
        // UpdateScrollTargetGroupMembership for the anchors this attach
        // transaction reached (html_anchor_element.cc:614-622).
        if !self.scroll_target_group_roots.is_empty() {
            self.UpdateScrollTargetGroupMemberships();
        }
    }

    /// The ScrollMarkerGroupData owners of this document, in arena order:
    /// the ScrollMarkerGroupPseudoElements and the scroll-target-group scope
    /// roots, the PostLayoutSnapshotClients LocalFrame::
    /// UpdatePostLayoutSnapshotClients visits for scroll markers.
    pub fn ScrollMarkerGroupOwners(&self) -> Vec<usize> {
        let mut owners = self
            .generated_pseudo_facts
            .iter()
            .filter(|(_, facts)| {
                matches!(
                    facts.pseudo_id,
                    PseudoId::kPseudoIdScrollMarkerGroupBefore
                        | PseudoId::kPseudoIdScrollMarkerGroupAfter
                )
            })
            .map(|(&group, _)| group)
            .chain(self.scroll_target_group_roots.iter().copied())
            .filter(|&group| self.arena[group].scroll_marker_group_data.is_some())
            .collect::<Vec<_>>();
        owners.sort_unstable();
        owners
    }

    /// Whether any ScrollMarkerGroupData owner exists: a
    /// ScrollMarkerGroupPseudoElement or a scroll-target-group scope root.
    pub fn HasScrollMarkerGroupData(&self) -> bool {
        self.HasScrollMarkerGroups() || !self.scroll_target_group_roots.is_empty()
    }

    /// The scroll-target-group scope tree's response to `element`'s new
    /// ComputedStyle: an element whose style creates a scope becomes a scope
    /// root with its Element::EnsureScrollTargetGroupData (element.cc:
    /// 13930-13932); one that stops creating it loses the data
    /// (Element::RemoveScrollTargetGroupData, element.cc:13934-13943:
    /// ClearFocusGroup, the scroller subscriptions and the data). Anchors
    /// move between scopes at the next UpdateScrollTargetGroupMemberships.
    pub(super) fn UpdateScrollTargetGroupScope(&mut self, element: usize, creates_scope: bool) {
        if creates_scope {
            if self.scroll_target_group_roots.insert(element) {
                self.EnsureScrollTargetGroupData(element);
            }
            return;
        }
        if !self.scroll_target_group_roots.remove(&element) {
            return;
        }
        self.RemoveScrollTargetGroupData(element);
    }

    /// Element::RemoveScrollTargetGroupData (element.cc:13934-13943). The
    /// selected anchor no longer matches :target-current once its container
    /// data is gone (selector_checker.cc:2858-2899).
    fn RemoveScrollTargetGroupData(&mut self, element: usize) {
        let Some(data) = self.arena[element].scroll_marker_group_data.as_ref() else {
            return;
        };
        let selected = data.selected;
        let anchors = data.focus_group.clone();
        self.ClearScrollMarkerFocusGroup(element);
        for anchor in anchors {
            self.scroll_target_group_anchor_targets.remove(&anchor);
        }
        self.arena[element].scroll_marker_group_data = None;
        if let Some(selected) = selected {
            self.ControlPseudoStateChanged(
                selected,
                crate::style_state::ControlPseudoState::TargetCurrent,
            );
        }
    }

    /// OrderedScope<HTMLAnchorElement>::CreatesScope (scroll_target_group_
    /// scope.cc:77-82) over the element's ComputedStyle.
    fn CreatesScrollTargetGroupScope(&self, element: usize) -> bool {
        self.arena[element].node_type == DOMNodeType::kElement
            && self
                .ResolvedStyleFor(element)
                .and_then(|style| style.ComputedStyle())
                .is_some_and(|style| !style.ScrollTargetGroupNone())
    }

    /// HTMLAnchorElement::ResolveScrollTargetElement (html_anchor_element.
    /// cc:707-716): the element Document::FindAnchor finds for the fragment
    /// of the anchor's URL; None without a fragment identifier.
    fn ResolveScrollTargetElement(&self, anchor: usize) -> Option<usize> {
        let href = self.Node(anchor).FindAttribute("href")?;
        let (_, fragment) = href.value.split_once('#')?;
        self.FindFragmentAnchor(fragment)
            .filter(|&target| self.arena[target].node_type == DOMNodeType::kElement)
    }

    /// OrderedScope<HTMLAnchorElement>::OnScopeCreated's traversal
    /// (scroll_target_group_scope.cc:176-207): `root`'s descendants in
    /// LayoutTreeBuilderTraversal order, skipping nested scope subtrees,
    /// with HTMLAnchorElement::UpdateScrollTargetGroupMembership's checks
    /// (html_anchor_element.cc:625-674) for each <a>: it has a LayoutObject
    /// (a generated box) and a URL fragment naming an element. Returns
    /// (anchor, its cached scroll target) in tree order.
    fn CollectScrollTargetGroupAnchors(&self, root: usize) -> Vec<(usize, usize)> {
        let mut anchors = Vec::new();
        let mut stack = Vec::new();
        let mut child = self.LayoutTreeBuilderFirstChild(root);
        loop {
            let Some(node) = child else {
                match stack.pop() {
                    Some(parent) => {
                        child = self.LayoutTreeBuilderNextSibling(parent);
                        continue;
                    }
                    None => break,
                }
            };
            let descend = self.arena[node].node_type == DOMNodeType::kElement
                && self.PseudoElementFacts(node).is_none()
                && !self.CreatesScrollTargetGroupScope(node);
            if descend {
                if self.Node(node).IsHTMLElement("a")
                    && self
                        .ResolvedStyleFor(node)
                        .is_some_and(|style| style.generates_box)
                {
                    if let Some(target) = self.ResolveScrollTargetElement(node) {
                        anchors.push((node, target));
                    }
                }
                if let Some(first) = self.LayoutTreeBuilderFirstChild(node) {
                    stack.push(node);
                    child = Some(first);
                    continue;
                }
            }
            child = self.LayoutTreeBuilderNextSibling(node);
        }
        anchors
    }

    /// The scroll-target-group scope tree after a layout-tree transaction:
    /// each scope root's focus group is the anchors that
    /// HTMLAnchorElement::UpdateScrollTargetGroupMembership attaches to it
    /// (OrderedScope::AttachItem keeps tree order), an anchor that left
    /// (ClearScrollTargetGroupMembership) is removed, and a scope whose
    /// anchors changed chooses again at the next post-layout snapshot
    /// (ScrollTargetGroupScopeTree::UpdateOutermostDirtyScope ->
    /// UpdateItemsInScope -> UpdateSelectedScrollMarker, scroll_target_
    /// group_scope.cc:160-174). A root that left the document drops its scope.
    pub fn UpdateScrollTargetGroupMemberships(&mut self) {
        let roots = self.scroll_target_group_roots.iter().copied().collect::<Vec<_>>();
        for root in roots {
            let connected = self.arena[root].node_type == DOMNodeType::kElement
                && self.IsConnectedToDocument(root)
                && self.CreatesScrollTargetGroupScope(root);
            if !connected {
                self.scroll_target_group_roots.remove(&root);
                self.RemoveScrollTargetGroupData(root);
                continue;
            }
            self.EnsureScrollTargetGroupData(root);
            let anchors = self.CollectScrollTargetGroupAnchors(root);
            let current = self.ScrollMarkers(root).to_vec();
            let unchanged = current.len() == anchors.len()
                && current.iter().zip(&anchors).all(|(&a, &(b, target))| {
                    a == b && self.scroll_target_group_anchor_targets.get(&a) == Some(&target)
                });
            if unchanged {
                continue;
            }
            for &anchor in &current {
                if !anchors.iter().any(|&(kept, _)| kept == anchor) {
                    self.RemoveFromScrollMarkerFocusGroup(root, anchor);
                    self.scroll_target_group_anchor_targets.remove(&anchor);
                    self.ControlPseudoStateChanged(
                        anchor,
                        crate::style_state::ControlPseudoState::TargetCurrent,
                    );
                }
            }
            // Re-attach in tree order: the focus group keeps its selection.
            if let Some(data) = self.arena[root].scroll_marker_group_data.as_mut() {
                data.focus_group.clear();
                data.needs_scrollers_map_update = true;
            }
            for &(anchor, target) in &anchors {
                self.AddToScrollMarkerFocusGroup(root, anchor);
                self.scroll_target_group_anchor_targets.insert(anchor, target);
            }
            self.UpdateSelectedScrollMarker(root);
        }
    }

    /// PaintLayerScrollableArea::UpdateScrollMarkers for every group after a
    /// layout that did work (paint_layer_scrollable_area.cc:1146, run by
    /// UpdateAfterLayout of each laid-out scroller): mark each unpinned
    /// group for a full choice at the next snapshot.
    pub fn UpdateScrollMarkersAfterLayout(&mut self) {
        for group in self.ScrollMarkerGroupOwners() {
            self.UpdateSelectedScrollMarker(group);
        }
    }

    /// ScrollableArea::UpdateScrollMarkers of the scroller `node_id` (its
    /// ScrollMarkerGroupPseudoElement::UpdateSelectedScrollMarker,
    /// scroll_marker_group_pseudo_element.cc:208-219): called where the
    /// scroller's offset changed (scrollable_area.cc:264,406,573). The
    /// document element's group follows the viewport's offset. Returns
    /// whether a group was marked.
    pub fn UpdateScrollMarkersForScroller(
        &mut self,
        node_id: u64,
        scroller_has_layout_box: bool,
        scroller_is_scroll_container: bool,
    ) -> bool {
        let Some(node) = self.FindNodeById(node_id) else {
            return false;
        };
        // PaintLayerScrollableArea::UpdateScrollMarkers' second half
        // (paint_layer_scrollable_area.cc:3666-3669): the scroll-target-group
        // data subscribed to this area (ScrollMarkerGroupData::
        // UpdateScrollableAreaSubscriptions, scroll_marker_group_data.cc:
        // 623-652, subscribes each anchor target's containing scroll
        // container). The DOM cannot name the containing scroll container,
        // so every group with a target inside the moved scroller (or any
        // group, for the viewport) chooses again.
        let mut marked = false;
        if !self.scroll_target_group_roots.is_empty() {
            let is_viewport = self.arena[node].node_type == DOMNodeType::kDocument
                || self.DocumentElement() == Some(node);
            let roots = self.scroll_target_group_roots.iter().copied().collect::<Vec<_>>();
            for root in roots {
                let subscribed = is_viewport
                    || self.ScrollMarkers(root).iter().any(|anchor| {
                        self.scroll_target_group_anchor_targets
                            .get(anchor)
                            .is_some_and(|&target| {
                                target != node && self.IsShadowIncludingInclusiveAncestor(node, target)
                            })
                    });
                if subscribed {
                    self.UpdateSelectedScrollMarker(root);
                    marked = true;
                }
            }
        }
        let Some(group) = self.ScrollMarkerGroupPseudoElement(node) else {
            return marked;
        };
        let group_id = self.arena[group].id;
        self.UpdateScrollMarkers(group_id, scroller_has_layout_box, scroller_is_scroll_container)
            || marked
    }

    /// ScrollableArea::DidCompositorScroll / SetScrollOffset's
    /// `group->UnPinSelectedMarker()` for a non-targeted scroll
    /// (scrollable_area.cc:322-326,1106-1116): an ordinary scroll of the
    /// scroller ends the activation's pin.
    pub fn UnPinScrollMarkerGroupForScroller(&mut self, node_id: u64) {
        let Some(group) = self
            .FindNodeById(node_id)
            .and_then(|node| self.ScrollMarkerGroupPseudoElement(node))
        else {
            return;
        };
        if let Some(data) = self.arena[group].scroll_marker_group_data.as_mut() {
            data.selected_is_pinned = false;
        }
    }

    /// ScrollMarkerGroupData::SelectedMarkerIsPinned of the scroller
    /// `node_id`'s group.
    pub fn ScrollMarkerGroupSelectedIsPinned(&self, node_id: u64) -> bool {
        self.FindNodeById(node_id)
            .and_then(|node| self.ScrollMarkerGroupPseudoElement(node))
            .and_then(|group| self.arena[group].scroll_marker_group_data.as_ref())
            .is_some_and(|data| data.selected_is_pinned)
    }

    /// The reading half of LocalFrame::UpdatePostLayoutSnapshotClients for
    /// the scroll-marker clients: ScrollMarkerGroupData::UpdateSnapshot's
    /// ChooseMarkerRecursively (scroll_marker_group_data.cc:676-685) for each
    /// group that needs a full update, over Layout's resident geometry while
    /// the Document is leased to Layout. Returns (group, chosen marker).
    pub fn ChooseScrollMarkerSnapshots(
        &self,
        layout: &dyn ScrollMarkerLayout,
    ) -> Vec<(usize, Option<usize>)> {
        self.ScrollMarkerGroupOwners()
            .into_iter()
            .map(|group| {
                let chosen = self
                    .ScrollMarkerSnapshotNeedsChoice(group)
                    .then(|| self.ChooseMarkerRecursively(group, layout))
                    .flatten();
                (group, chosen)
            })
            .collect()
    }

    /// The writing half: ScrollMarkerGroupData::UpdateSnapshot's
    /// MaybeSetPendingSelectedMarker and ApplyPendingScrollMarker per group
    /// (cc:686-691). Returns true when a group applied a pending marker,
    /// which can dirty style (:target-current / :target-before /
    /// :target-after): the lifecycle runs style and layout again
    /// (LocalFrameView::RunSnapshotPostLayoutStateSteps,
    /// local_frame_view.cc:2668-2700).
    pub fn ApplyScrollMarkerSnapshots(&mut self, choices: Vec<(usize, Option<usize>)>) -> bool {
        let mut applied = false;
        for (group, chosen) in choices {
            if self.arena[group].scroll_marker_group_data.is_none() {
                continue;
            }
            applied |= self.UpdateScrollMarkerSnapshot(group, chosen);
        }
        applied
    }

    /// ScrollTargetElement (scroll_marker_group_data.cc:23-34): a
    /// ::scroll-marker's ultimate originating element; an <a> scroll marker's
    /// HTMLAnchorElement::ScrollTargetElement (its cached_scroll_target_).
    fn ScrollMarkerTargetElement(&self, marker: usize) -> Option<usize> {
        if self
            .PseudoElementFacts(marker)
            .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker)
        {
            let mut origin = marker;
            while let Some(facts) = self.PseudoElementFacts(origin) {
                origin = facts.originating_element;
            }
            return Some(origin);
        }
        if self.Node(marker).IsHTMLElement("a") {
            return self.scroll_target_group_anchor_targets.get(&marker).copied();
        }
        Some(marker)
    }

    /// NearestScrollContainer (scroll_marker_group_data.cc:520-529): the
    /// first LayoutTreeBuilderTraversal::Parent ancestor whose LayoutObject
    /// is a scroll container.
    fn NearestScrollContainer(&self, node: usize, layout: &dyn ScrollMarkerLayout) -> Option<usize> {
        let mut ancestor = self.LayoutTreeBuilderTraversalParent(node);
        while let Some(current) = ancestor {
            if layout.IsScrollContainer(self.arena[current].id) {
                return Some(current);
            }
            ancestor = self.LayoutTreeBuilderTraversalParent(current);
        }
        None
    }

    /// Node::CommonAncestor(other, LayoutTreeBuilderTraversal::Parent).
    fn LayoutTreeBuilderCommonAncestor(&self, a: usize, b: usize) -> Option<usize> {
        let mut ancestors = std::collections::HashSet::new();
        let mut current = Some(a);
        while let Some(node) = current {
            ancestors.insert(node);
            current = self.LayoutTreeBuilderTraversalParent(node);
        }
        let mut current = Some(b);
        while let Some(node) = current {
            if ancestors.contains(&node) {
                return Some(node);
            }
            current = self.LayoutTreeBuilderTraversalParent(node);
        }
        None
    }

    /// ScrollMarkerGroupData::ChooseMarkerRecursively (scroll_marker_group_
    /// data.cc:531-614), following
    /// https://drafts.csswg.org/css-overflow-5/#example-d2ca6884. The
    /// autofill-preview early return (cc:589-596) has no previewed form
    /// control scroller here.
    fn ChooseMarkerRecursively(&self, owner: usize, layout: &dyn ScrollMarkerLayout) -> Option<usize> {
        let focus_group = self.ScrollMarkers(owner).to_vec();
        if focus_group.is_empty() {
            return None;
        }
        let targets: Vec<Option<usize>> = focus_group
            .iter()
            .map(|&marker| {
                let is_pseudo_marker = self
                    .PseudoElementFacts(marker)
                    .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker);
                if is_pseudo_marker {
                    Some(marker)
                } else {
                    self.ScrollMarkerTargetElement(marker)
                }
            })
            .collect();
        let nearest: Vec<Option<usize>> = targets
            .iter()
            .map(|target| target.and_then(|target| self.NearestScrollContainer(target, layout)))
            .collect();
        // 1. NearestCommonAncestorScrollContainer (cc:497-518).
        let mut common = nearest[0];
        for scroller in &nearest {
            let Some(scroller) = *scroller else {
                common = None;
                break;
            };
            if let Some(current) = common {
                common = self.LayoutTreeBuilderCommonAncestor(current, scroller);
            }
        }
        let mut scroller = None;
        let mut ancestor = common;
        while let Some(node) = ancestor {
            if layout.IsScrollContainer(self.arena[node].id) {
                scroller = Some(node);
                break;
            }
            ancestor = self.LayoutTreeBuilderTraversalParent(node);
        }
        // 2. Let active be scroller.
        let mut active = scroller;
        // 3. While active is a scroll container containing scroll target
        // elements targeted by group:
        while let Some(current) = active {
            if !layout.IsScrollContainer(self.arena[current].id) {
                break;
            }
            let scroller = current;
            let mut candidates = Vec::new();
            for index in 0..focus_group.len() {
                let marker = focus_group[index];
                let target_scroller = nearest[index];
                if targets[index].is_some() && target_scroller == Some(scroller) {
                    candidates.push(marker);
                }
                if let Some(target_scroller) = target_scroller {
                    if self.NearestScrollContainer(target_scroller, layout) == Some(scroller) {
                        candidates.push(target_scroller);
                    }
                }
            }
            if candidates.is_empty() {
                break;
            }
            let scroller_id = self.arena[scroller].id;
            let facts = layout.Scroller(scroller_id)?;
            // ChooseMarker (cc:450-485) at
            // GetScrollOffsetForScrollMarkerUpdate, positioned by
            // ScrollMarkerChooser::GetScrollTargetPosition.
            let mut offsets = std::collections::HashMap::new();
            for &candidate in &candidates {
                let target = self.ScrollMarkerTargetElement(candidate);
                let offset = target.and_then(|target| {
                    layout.ScrollTargetOffset(scroller_id, self.arena[target].id)
                });
                offsets.insert(candidate, offset);
            }
            active = ChooseScrollMarker(
                facts.horizontal_writing_mode,
                facts.x,
                facts.y,
                &candidates,
                |candidate, is_y| {
                    offsets
                        .get(&candidate)
                        .copied()
                        .flatten()
                        .map(|(x, y)| if is_y { y } else { x })
                },
            );
        }
        // 4-5. DynamicTo<Element>(active).
        active.filter(|&node| self.arena[node].node_type == DOMNodeType::kElement)
    }

    /// PaintLayerScrollableArea::GetScrollMarkerGroup, source.cc:3630-3650.
    /// GeneratedPseudoElement is the canonical identity lookup; CSS style bits
    /// cannot establish the existence of a ScrollMarkerGroupPseudoElement.
    pub fn GetScrollMarkerGroupForScroller(&self, node_id: u64) -> Option<u64> {
        let node = self.FindNodeById(node_id)?;
        let element = match self.arena[node].node_type {
            DOMNodeType::kElement => node,
            DOMNodeType::kDocument => self.arena[node]
                .children
                .iter()
                .copied()
                .find(|&child| self.arena[child].node_type == DOMNodeType::kElement)?,
            _ => return None,
        };
        // An existing before wins even if its subtype check were to fail.
        let group = self
            .GeneratedPseudoElement(element, PseudoId::kPseudoIdScrollMarkerGroupBefore)
            .or_else(|| {
                self.GeneratedPseudoElement(element, PseudoId::kPseudoIdScrollMarkerGroupAfter)
            })?;
        self.arena[group].scroll_marker_group_data.as_ref()?;
        Some(self.arena[group].id)
    }

    pub fn ScrollMarkerGroupState(&self, group_id: u64) -> Option<DOMScrollMarkerGroupState> {
        let group = self.FindNodeById(group_id)?;
        let data = self.arena[group].scroll_marker_group_data.as_ref()?;
        Some(DOMScrollMarkerGroupState {
            selected: data.selected.map(|marker| self.arena[marker].id),
            pending_selected: data.pending_selected.map(|marker| self.arena[marker].id),
            selected_is_pinned: data.selected_is_pinned,
            apply_snap_alignment: data.apply_snap_alignment,
            invalidation: data.invalidation,
        })
    }

    /// The ScrollMarkerGroupData owner `marker` belongs to:
    /// ScrollMarkerPseudoElement::ScrollMarkerGroup() for a ::scroll-marker,
    /// HTMLAnchorElement::GetScrollTargetGroupContainerData() for an <a>.
    pub fn ScrollMarkerGroupOwner(&self, marker: usize) -> Option<usize> {
        self.arena[marker].scroll_marker_group_owner
    }

    /// ScrollMarkerGroupData::Selected (cc:446-448) of `owner`'s data.
    pub fn SelectedScrollMarker(&self, owner: usize) -> Option<usize> {
        self.arena[owner].scroll_marker_group_data.as_ref()?.selected
    }

    /// ScrollMarkerPseudoElement::IsSelected (is_selected_).
    pub fn ScrollMarkerIsSelected(&self, marker: usize) -> bool {
        self.arena[marker].scroll_marker_is_selected
    }

    /// ScrollMarkerGroupData::ScrollMarkers (focus_group_).
    pub fn ScrollMarkers(&self, owner: usize) -> &[usize] {
        self.arena[owner]
            .scroll_marker_group_data
            .as_ref()
            .map_or(&[], |data| &data.focus_group[..])
    }

    /// Element::EnsureScrollTargetGroupData (element.cc:13930-13932): the
    /// data a `scroll-target-group` scope root owns for its anchors.
    pub fn EnsureScrollTargetGroupData(&mut self, element: usize) {
        self.arena[element]
            .scroll_marker_group_data
            .get_or_insert_with(Box::default);
    }

    /// ScrollMarkerGroupData::AddToFocusGroup (cc:298-308), with
    /// ScrollMarkerPseudoElement::SetScrollMarkerGroup's back link
    /// (scroll_marker_pseudo_element.cc:116-125) or
    /// Element::SetScrollTargetGroupContainerData for an <a>.
    pub fn AddToScrollMarkerFocusGroup(&mut self, owner: usize, marker: usize) {
        let is_anchor = self.Node(marker).IsHTMLElement("a");
        debug_assert!(
            is_anchor
                || self
                    .PseudoElementFacts(marker)
                    .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker)
        );
        if let Some(previous) = self.arena[marker].scroll_marker_group_owner {
            if previous != owner {
                self.RemoveFromScrollMarkerFocusGroup(previous, marker);
            }
        }
        let data = self.arena[owner]
            .scroll_marker_group_data
            .as_mut()
            .expect("ScrollMarkerGroupData owner required");
        if is_anchor {
            data.needs_scrollers_map_update = true;
        }
        data.focus_group.push(marker);
        self.arena[marker].scroll_marker_group_owner = Some(owner);
    }

    /// ScrollMarkerGroupData::RemoveFromFocusGroup, cc:310-332.
    pub fn RemoveFromScrollMarkerFocusGroup(&mut self, owner: usize, marker: usize) {
        let is_anchor = self.Node(marker).IsHTMLElement("a");
        if self.arena[marker].scroll_marker_group_owner == Some(owner) {
            self.arena[marker].scroll_marker_group_owner = None;
        }
        let Some(data) = self.arena[owner].scroll_marker_group_data.as_mut() else {
            return;
        };
        if let Some(mut index) = data.focus_group.iter().position(|&m| m == marker) {
            data.focus_group.remove(index);
            if is_anchor {
                data.needs_scrollers_map_update = true;
            }
            if data.selected == Some(marker) {
                if index == data.focus_group.len() {
                    if index == 0 {
                        data.selected = None;
                        return;
                    }
                    index -= 1;
                }
                data.selected = Some(data.focus_group[index]);
            }
        } else if data.selected == Some(marker) {
            data.selected = None;
        }
    }

    /// ScrollMarkerGroupData::ClearFocusGroup, cc:334-337.
    pub fn ClearScrollMarkerFocusGroup(&mut self, owner: usize) {
        let Some(data) = self.arena[owner].scroll_marker_group_data.as_mut() else {
            return;
        };
        data.MaybeSetPendingSelectedMarker(None, true);
        let markers = std::mem::take(&mut data.focus_group);
        for marker in markers {
            if self.arena[marker].scroll_marker_group_owner == Some(owner) {
                self.arena[marker].scroll_marker_group_owner = None;
            }
        }
    }

    /// ScrollMarkerGroupPseudoElement::Dispose (group.cc:187-202): unlink
    /// every marker, deselect the selected one and clear the group.
    pub(super) fn DisposeScrollMarkerGroup(&mut self, group: usize) {
        let Some(data) = self.arena[group].scroll_marker_group_data.as_ref() else {
            return;
        };
        let markers = data.focus_group.clone();
        let selected = data.selected;
        for marker in markers {
            self.RemoveFromScrollMarkerFocusGroup(group, marker);
        }
        if let Some(selected) = selected {
            self.SetScrollMarkerSelected(selected, false, true);
        }
        self.ClearScrollMarkerFocusGroup(group);
        self.RemovePendingScrollMarkerSelectionUpdate(group);
    }

    /// ScrollMarkerPseudoElement::Dispose / RemovedFrom:
    /// SetScrollMarkerGroup(nullptr) (scroll_marker_pseudo_element.cc:279-287).
    pub(super) fn DisposeScrollMarker(&mut self, marker: usize) {
        if let Some(owner) = self.arena[marker].scroll_marker_group_owner {
            self.RemoveFromScrollMarkerFocusGroup(owner, marker);
        }
    }

    /// ScrollMarkerPseudoElement::SetSelected (scroll_marker_pseudo_element.cc:
    /// 127-164): the is_selected_ bit and PseudoStateChanged(kPseudoTargetCurrent);
    /// a newly selected marker of a group queues its deferred scroll into
    /// view (LocalFrameView::AddPendingScrollMarkerSelectionUpdate, lines
    /// 148-163). The group's LayoutBox check is the executing frame view's:
    /// a group without a scrolling box scrolls nothing. The tabs-mode
    /// accessibility update (lines 134-147) is behind the experimental
    /// CSSScrollMarkerGroupModes.
    fn SetScrollMarkerSelected(&mut self, marker: usize, value: bool, apply_snap_alignment: bool) {
        if self.arena[marker].scroll_marker_is_selected == value {
            return;
        }
        self.arena[marker].scroll_marker_is_selected = value;
        self.ControlPseudoStateChanged(
            marker,
            crate::style_state::ControlPseudoState::TargetCurrent,
        );
        if value {
            if let Some(group) = self.arena[marker].scroll_marker_group_owner {
                self.AddPendingScrollMarkerSelectionUpdate(group, apply_snap_alignment);
            }
        }
    }

    /// LocalFrameView::AddPendingScrollMarkerSelectionUpdate (local_frame_
    /// view.cc:5630-5639): HeapHashMap::insert keeps an existing entry.
    fn AddPendingScrollMarkerSelectionUpdate(&mut self, group: usize, apply_snap: bool) {
        if !self
            .pending_scroll_marker_selection_updates
            .iter()
            .any(|&(pending, _)| pending == group)
        {
            self.pending_scroll_marker_selection_updates
                .push((group, apply_snap));
        }
    }

    /// LocalFrameView::RemovePendingScrollMarkerSelectionUpdate (local_frame_
    /// view.cc:5641-5646).
    fn RemovePendingScrollMarkerSelectionUpdate(&mut self, group: usize) {
        self.pending_scroll_marker_selection_updates
            .retain(|&(pending, _)| pending != group);
    }

    /// Whether a ::scroll-marker-group waits for
    /// ExecutePendingScrollMarkerSelectionUpdates.
    pub fn HasPendingScrollMarkerSelectionUpdates(&self) -> bool {
        !self.pending_scroll_marker_selection_updates.is_empty()
    }

    /// LocalFrameView::ExecutePendingScrollMarkerSelectionUpdates (local_
    /// frame_view.cc:5648-5657) up to ScrollMarkerGroupPseudoElement::
    /// ScrollSelectedIntoView (scroll_marker_group_pseudo_element.cc:233-237)
    /// and ScrollMarkerPseudoElement::ScrollIntoView's DOM checks
    /// (scroll_marker_pseudo_element.cc:166-172): takes the queue and returns
    /// (group id, selected marker id, apply_snap_alignment) for each group
    /// whose selected marker is still selected and in the group. Layout
    /// performs the scroll in the group box's own ScrollableArea.
    pub fn TakePendingScrollMarkerSelectionUpdates(&mut self) -> Vec<(u64, u64, bool)> {
        let updates = std::mem::take(&mut self.pending_scroll_marker_selection_updates);
        updates
            .into_iter()
            .filter_map(|(group, apply_snap)| {
                let selected = self.arena[group].scroll_marker_group_data.as_ref()?.selected?;
                let in_group = self.arena[selected].scroll_marker_is_selected
                    && self.arena[selected].scroll_marker_group_owner == Some(group);
                in_group.then(|| (self.arena[group].id, self.arena[selected].id, apply_snap))
            })
            .collect()
    }

    /// ScrollMarkerGroupData::FindNextScrollMarker /
    /// FindPreviousScrollMarker (scroll_marker_group_data.cc:661-674): the
    /// marker after (or before) `current` in the focus group, wrapping.
    fn FindAdjacentScrollMarker(&self, owner: usize, current: Option<usize>, next: bool) -> Option<usize> {
        let markers = self.ScrollMarkers(owner);
        let current = current?;
        let index = markers.iter().position(|&marker| marker == current)?;
        let last = markers.len() - 1;
        Some(if next {
            markers[if index == last { 0 } else { index + 1 }]
        } else {
            markers[if index == 0 { last } else { index - 1 }]
        })
    }

    /// What ScrollMarkerPseudoElement::DefaultEventHandler
    /// (scroll_marker_pseudo_element.cc:58-114) and ScrollMarkerGroup
    /// PseudoElement::ActivateScrollMarker (scroll_marker_group_pseudo_
    /// element.cc:82-143) read from the DOM for the ::scroll-marker
    /// `marker_id`: None unless it is a ::scroll-marker in a group whose
    /// parentElement exists (`scroll_marker_group_ && scroll_marker_group_->
    /// parentElement()`).
    pub fn ScrollMarkerActivationFacts(&self, marker_id: u64) -> Option<ScrollMarkerActivationFacts> {
        let marker = self.FindNodeById(marker_id)?;
        let facts = self.PseudoElementFacts(marker)?;
        if facts.pseudo_id != PseudoId::kPseudoIdScrollMarker {
            return None;
        }
        let group = self.arena[marker].scroll_marker_group_owner?;
        let group_facts = self.PseudoElementFacts(group)?;
        let group_parent = self.Node(group).Parent()?;
        let selected = self.SelectedScrollMarker(group);
        let id = |node: usize| self.arena[node].id;
        Some(ScrollMarkerActivationFacts {
            group_id: id(group),
            group_parent_id: id(group_parent),
            group_origin_id: id(group_facts.originating_element),
            marker_origin_id: id(facts.originating_element),
            marker_parent_id: id(self.Node(marker).Parent()?),
            next_marker_id: self
                .FindAdjacentScrollMarker(group, selected, true)
                .map(id),
            previous_marker_id: self
                .FindAdjacentScrollMarker(group, selected, false)
                .map(id),
        })
    }

    /// ScrollMarkerGroupPseudoElement::ActivateScrollMarker's selection
    /// (scroll_marker_group_pseudo_element.cc:127-131): nothing once the
    /// focus change disconnected the group, the marker or its parent;
    /// otherwise SetSelected -> ScrollMarkerGroupData::
    /// MaybeSetPendingSelectedMarker (cc:145-150). The ApplyPendingScrollMarker
    /// at the next post-layout snapshot selects it. Returns whether the marker
    /// was still connected to its group.
    pub fn SelectActivatedScrollMarker(
        &mut self,
        group_id: u64,
        marker_id: u64,
        apply_snap_alignment: bool,
    ) -> bool {
        let (Some(group), Some(marker)) = (self.FindNodeById(group_id), self.FindNodeById(marker_id))
        else {
            return false;
        };
        if self.arena[marker].scroll_marker_group_owner != Some(group)
            || self.Node(group).Parent().is_none()
            || self.Node(marker).Parent().is_none()
        {
            return false;
        }
        let Some(data) = self.arena[group].scroll_marker_group_data.as_mut() else {
            return false;
        };
        data.MaybeSetPendingSelectedMarker(Some(marker), apply_snap_alignment);
        true
    }

    /// scroll_into_view_util::PerformBubblingScrollIntoViewWithResult's pin
    /// for the group scroller a targeted scroll reaches (scroll_into_view_
    /// util.cc:356-375): FindScrollMarkerForTargetedScroll (cc:48-160) of the
    /// scrolled target element in that scroller's group, then
    /// PinSelectedMarker of the marker found, or UnPinSelectedMarker. The
    /// target here is the activated marker's originating element, whose own
    /// ::scroll-marker in the group is the first match (cc:59-65); the
    /// pre-order search for an earlier marker and the ::column check
    /// (cc:67-160) serve targets without their own marker, which a marker
    /// activation never scrolls to.
    pub fn PinScrollMarkerForTargetedScroll(&mut self, group_id: u64, target_id: u64) {
        let (Some(group), Some(target)) = (self.FindNodeById(group_id), self.FindNodeById(target_id))
        else {
            return;
        };
        if self.arena[group].scroll_marker_group_data.is_none() {
            return;
        }
        let marker = if self
            .PseudoElementFacts(target)
            .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker)
        {
            Some(target)
        } else {
            self.GeneratedPseudoElement(target, PseudoId::kPseudoIdScrollMarker)
        }
        .filter(|&marker| self.arena[marker].scroll_marker_group_owner == Some(group));
        let data = self.arena[group]
            .scroll_marker_group_data
            .as_mut()
            .expect("checked above");
        match marker {
            Some(marker) => {
                data.SetPendingSelectedMarker(Some(marker), true);
                data.selected_is_pinned = true;
            }
            None => data.selected_is_pinned = false,
        }
    }

    // ScrollMarkerGroupPseudoElement::SetSelected, cc:146-150, delegates to
    // data::MaybeSetPendingSelectedMarker, cc:424-435; no snapshot is applied.
    pub fn SetPendingSelectedScrollMarker(
        &mut self,
        group_id: u64,
        marker_id: Option<u64>,
        apply_snap_alignment: bool,
    ) {
        let group = self
            .FindNodeById(group_id)
            .expect("native scroll-marker group must exist");
        let marker = marker_id.map(|id| {
            self.FindNodeById(id)
                .expect("native scroll marker must exist")
        });
        if let Some(marker) = marker {
            assert!(self
                .PseudoElementFacts(marker)
                .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker));
        }
        self.arena[group]
            .scroll_marker_group_data
            .as_mut()
            .expect("native ScrollMarkerGroupPseudoElement required")
            .MaybeSetPendingSelectedMarker(marker, apply_snap_alignment);
    }

    // source group.cc:156-159, data.h:123-126. Pin always writes pending first.
    pub fn PinSelectedMarker(&mut self, group_id: u64, marker_id: Option<u64>) {
        let group = self
            .FindNodeById(group_id)
            .expect("native scroll-marker group must exist");
        let marker = marker_id.map(|id| {
            self.FindNodeById(id)
                .expect("native scroll marker must exist")
        });
        if let Some(marker) = marker {
            assert!(self
                .PseudoElementFacts(marker)
                .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker));
        }
        let data = self.arena[group]
            .scroll_marker_group_data
            .as_mut()
            .expect("native ScrollMarkerGroupPseudoElement required");
        data.SetPendingSelectedMarker(marker, true);
        data.selected_is_pinned = true;
    }

    // source group.cc:161-163; data.h:127.
    pub fn UnPinSelectedMarker(&mut self, group_id: u64) {
        let group = self
            .FindNodeById(group_id)
            .expect("native scroll-marker group must exist");
        self.arena[group]
            .scroll_marker_group_data
            .as_mut()
            .expect("native ScrollMarkerGroupPseudoElement required")
            .selected_is_pinned = false;
    }

    /// source group.cc:208-219 and data.cc:616-621. The caller supplies facts
    /// from the originating element's real native LayoutObject. This only
    /// invalidates; the choice and ApplyPendingScrollMarker run at the next
    /// post-layout snapshot (UpdateScrollMarkerSnapshot).
    pub fn UpdateScrollMarkers(
        &mut self,
        group_id: u64,
        scroller_has_layout_box: bool,
        scroller_is_scroll_container: bool,
    ) -> bool {
        let group = self
            .FindNodeById(group_id)
            .expect("native scroll-marker group must exist");
        let origin = self
            .PseudoElementFacts(group)
            .expect("native pseudo required")
            .originating_element;
        let is_document_element = self.arena[origin].parent.is_some_and(|parent| {
            self.arena[parent].node_type == DOMNodeType::kDocument
                && self.arena[parent]
                    .children
                    .iter()
                    .copied()
                    .find(|&child| self.arena[child].node_type == DOMNodeType::kElement)
                    == Some(origin)
        });
        if !scroller_has_layout_box || (!scroller_is_scroll_container && !is_document_element) {
            return false;
        }
        self.UpdateSelectedScrollMarker(group);
        true
    }

    /// ScrollMarkerGroupData::UpdateSelectedScrollMarker, cc:616-621; also
    /// reached for scroll-target-group data through
    /// PaintLayerScrollableArea::UpdateScrollMarkers (source.cc:3662-3670).
    pub fn UpdateSelectedScrollMarker(&mut self, owner: usize) {
        let Some(data) = self.arena[owner].scroll_marker_group_data.as_mut() else {
            return;
        };
        if !data.selected_is_pinned {
            data.invalidation = DOMScrollMarkerInvalidation::NeedsFullUpdate;
        }
    }

    /// The first half of ScrollMarkerGroupData::UpdateSnapshot (cc:676-685):
    /// whether the snapshot must run ChooseMarkerRecursively over Layout's
    /// geometry before UpdateScrollMarkerSnapshot.
    pub fn ScrollMarkerSnapshotNeedsChoice(&self, owner: usize) -> bool {
        self.arena[owner]
            .scroll_marker_group_data
            .as_ref()
            .is_some_and(|data| data.invalidation == DOMScrollMarkerInvalidation::NeedsFullUpdate)
    }

    /// ScrollMarkerGroupData::UpdateSnapshot, cc:676-691, with the marker
    /// ChooseMarkerRecursively selected (None when it chose none). Returns
    /// true when ApplyPendingScrollMarker ran.
    pub fn UpdateScrollMarkerSnapshot(&mut self, owner: usize, chosen: Option<usize>) -> bool {
        let Some(data) = self.arena[owner].scroll_marker_group_data.as_mut() else {
            return false;
        };
        if data.invalidation == DOMScrollMarkerInvalidation::NeedsFullUpdate {
            if let Some(selected) = chosen {
                // UpdateSnapshot avoids SetSelected here so that style is not
                // dirtied right after layout.
                data.MaybeSetPendingSelectedMarker(Some(selected), true);
            }
        }
        if data.invalidation >= DOMScrollMarkerInvalidation::NeedsActiveMarkerUpdate {
            self.ApplyPendingScrollMarker(owner);
            return true;
        }
        false
    }

    /// ScrollMarkerGroupData::ApplyPendingScrollMarker, cc:339-422. The
    /// tabs-mode column inactivity bits (lines 345-418) and the focus move
    /// from a focused old marker (lines 359-364) belong to ::column /
    /// focus owners that are not connected here.
    fn ApplyPendingScrollMarker(&mut self, owner: usize) {
        let data = self.arena[owner]
            .scroll_marker_group_data
            .as_mut()
            .expect("ScrollMarkerGroupData owner required");
        if data.invalidation == DOMScrollMarkerInvalidation::Clean {
            return;
        }
        data.invalidation = DOMScrollMarkerInvalidation::Clean;
        let old = data.selected;
        let new = data.pending_selected.take();
        data.selected = new;
        let apply_snap_alignment = std::mem::take(&mut data.apply_snap_alignment);
        let focus_group = data.focus_group.clone();
        use crate::style_state::ControlPseudoState;
        let is_pseudo_marker = |document: &Self, marker: usize| {
            document
                .PseudoElementFacts(marker)
                .is_some_and(|facts| facts.pseudo_id == PseudoId::kPseudoIdScrollMarker)
        };
        if let Some(old) = old {
            if is_pseudo_marker(self, old) {
                self.SetScrollMarkerSelected(old, false, true);
            } else if self.Node(old).IsHTMLElement("a") {
                self.ControlPseudoStateChanged(old, ControlPseudoState::TargetCurrent);
            }
        }
        if let Some(new) = new {
            if is_pseudo_marker(self, new) {
                self.SetScrollMarkerSelected(new, true, apply_snap_alignment);
            } else if self.Node(new).IsHTMLElement("a") {
                self.ControlPseudoStateChanged(new, ControlPseudoState::TargetCurrent);
            }
        }
        // CSSScrollMarkerTargetBeforeAfter (stable): every marker's
        // :target-before / :target-after may have changed.
        for marker in focus_group {
            self.ControlPseudoStateChanged(marker, ControlPseudoState::TargetBefore);
            self.ControlPseudoStateChanged(marker, ControlPseudoState::TargetAfter);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(intended: f32) -> ScrollMarkerChooserAxis {
        ScrollMarkerChooserAxis {
            min_position: 0.0,
            max_position: 1000.0,
            scrollport_length: 400.0,
            intended_position: intended,
        }
    }

    #[test]
    fn chooser_picks_the_last_reached_target() {
        let candidates = [(1, Some(100.0)), (2, Some(500.0)), (3, Some(800.0))];
        assert_eq!(ChooseScrollMarkers(axis(0.0), &candidates), vec![1]);
        assert_eq!(ChooseScrollMarkers(axis(510.0), &candidates), vec![2]);
        // An unreached target within half a scrollport that is closer wins.
        assert_eq!(ChooseScrollMarkers(axis(780.0), &candidates), vec![3]);
    }

    #[test]
    fn chooser_without_scroll_range_returns_every_candidate() {
        let mut flat = axis(0.0);
        flat.max_position = 0.0;
        let candidates = [(1, Some(0.0)), (2, None)];
        assert_eq!(ChooseScrollMarkers(flat, &candidates), vec![1, 2]);
    }
}
