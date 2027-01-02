// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! CSSAnimations named scroll/view timelines. Recalc tracks definitions
//! and references separately, including sources with no animation of their own.
use super::*;
use css_animation_update::{AnimationRangeOffset, CSSAnimationTimeline, ScrollTimelineSource};
use layout_style::style::css_timing_data::{
    CSSAnimationData, CSSTimingData, StyleTimeline, TimelineOffset,
};
use style_values::{CSSValueID, TimelineAxis, TimelineScroller};

#[derive(Default)]
pub(super) struct NamedTimelines {
    sources: HashSet<usize>,
    users: HashSet<usize>,
    dirty: bool,
    tree_version: u64,
    // Per scope element, the uniquely attached timeline, or None on conflict.
    attachments: HashMap<usize, HashMap<AtomicString, Option<ScrollTimelineSource>>>,
}

fn Style(document: &StyleDocument, index: usize) -> Option<&ComputedStyle> {
    document.Query(index).style?.ComputedStyle()
}

fn HasNames(style: &ComputedStyle) -> bool {
    style.ScrollTimelineName().iter().any(|name| !name.empty())
        || style.ViewTimelineName().iter().any(|name| !name.empty())
}

fn HasTimelineData(style: &ComputedStyle) -> bool {
    HasNames(style) || !style.TimelineScope().IsNone()
}

// cpp: css_timeline_map.cc:15-32.
fn InScope(style: &ComputedStyle, name: &AtomicString) -> bool {
    let scope = style.TimelineScope();
    scope.IsAll() || scope.Names().contains(name)
}

// cpp: css_animations.cc:779-861,1151-1203. Each map keeps the last
// definition per name. A shorter axis or inset list repeats its last value.
fn SpecifiedTimeline(
    style: &ComputedStyle,
    node_id: u64,
    name: &AtomicString,
    view: bool,
) -> Option<ScrollTimelineSource> {
    let (names, axes) = if view {
        (style.ViewTimelineName(), style.ViewTimelineAxis())
    } else {
        (style.ScrollTimelineName(), style.ScrollTimelineAxis())
    };
    let index = names.iter().rposition(|candidate| candidate == name)?;
    let axis = axes
        .get(index)
        .or_else(|| axes.last())
        .copied()
        .unwrap_or(TimelineAxis::kBlock);
    let view_inset = view.then(|| {
        let insets = style.ViewTimelineInset();
        insets
            .get(index)
            .or_else(|| insets.last())
            .cloned()
            .unwrap_or_default()
    });
    Some(ScrollTimelineSource {
        node_id,
        scroller: if view {
            TimelineScroller::kNearest
        } else {
            TimelineScroller::kSelf
        },
        axis,
        view_inset,
    })
}

impl NamedTimelines {
    pub(super) fn StyleChanged(
        &mut self,
        index: usize,
        old: Option<&ComputedStyle>,
        new: Option<&ComputedStyle>,
    ) {
        // css_animations.cc:1151-1203,1322-1357. The source can change
        // even when the consuming element's CSSAnimationData is identical.
        if old.is_some_and(HasTimelineData) || new.is_some_and(HasTimelineData) {
            if !old.zip(new).is_some_and(|(old, new)| {
                old.ScrollTimelineName() == new.ScrollTimelineName()
                    && old.ScrollTimelineAxis() == new.ScrollTimelineAxis()
                    && old.ViewTimelineName() == new.ViewTimelineName()
                    && old.ViewTimelineAxis() == new.ViewTimelineAxis()
                    && old.ViewTimelineInset() == new.ViewTimelineInset()
                    && old.TimelineScope() == new.TimelineScope()
            }) {
                self.dirty = true;
                if new.is_some_and(HasNames) {
                    self.sources.insert(index);
                } else {
                    self.sources.remove(&index);
                }
            }
        }
        let animations = |style: &ComputedStyle| style.Animations().Get();
        let old = old.map(animations).unwrap_or_default();
        let new = new.map(animations).unwrap_or_default();
        if old != new {
            if unsafe { new.as_ref() }.is_some_and(|data| {
                data.TimelineList()
                    .iter()
                    .any(|timeline| matches!(timeline, StyleTimeline::Name(_)))
            }) {
                self.users.insert(index);
            } else {
                self.users.remove(&index);
            }
        }
    }

    pub(super) fn StyleCleared(&mut self, index: usize) {
        self.users.remove(&index);
        self.dirty |= self.sources.remove(&index) || self.attachments.contains_key(&index);
    }

    // cpp: css_animations.cc:1292-1357,1447-1471. A timeline attaches to
    // the closest inclusive scope for its name. Only visit sparse source
    // and user sets on a definition change or a tree mutation.
    pub(super) fn UpdateAttachments(&mut self, document: &StyleDocument, marked: &mut Vec<usize>) {
        let version = document.Query(document.Root()).DocumentInfo().DomTreeVersion();
        if !self.dirty && version == self.tree_version {
            return;
        }
        self.tree_version = version;
        self.dirty = false;
        self.attachments.clear();
        let connected =
            |&index: &usize| index < document.Query(document.Root()).DocumentInfo().node_count && ConnectedElement(document, index);
        self.users.retain(connected);
        self.sources.retain(connected);
        marked.extend(self.users.iter().copied());
        for &index in &self.sources {
            let Some(style) = Style(document, index) else {
                continue;
            };
            for (view, names) in [
                (false, style.ScrollTimelineName()),
                (true, style.ViewTimelineName()),
            ] {
                for (position, name) in names.iter().enumerate() {
                    if name.empty() || names[position + 1..].contains(name) {
                        continue;
                    }
                    let mut ancestor = Some(index);
                    while let Some(scope) = ancestor {
                        if Style(document, scope).is_some_and(|style| InScope(style, name)) {
                            // DeferredTimeline::EffectiveScrollTimeline
                            // (deferred_timeline.cc:89-99), default feature state.
                            self.attachments
                                .entry(scope)
                                .or_default()
                                .entry(name.clone())
                                .and_modify(|attached| *attached = None)
                                .or_insert_with(|| {
                                    SpecifiedTimeline(style, document.Query(index).node.Id(), name, view)
                                });
                            break;
                        }
                        ancestor = document.FlatTreeParentElement(scope);
                    }
                }
            }
        }
    }

    // cpp: css_animations.cc:929-931,1359-1445. None is a null timeline.
    // A matching scope without a unique attachment is an inactive timeline.
    fn FindAncestorTimeline(
        &self,
        document: &StyleDocument,
        index: usize,
        name: &AtomicString,
    ) -> Option<Option<ScrollTimelineSource>> {
        let mut ancestor = Some(index);
        while let Some(element) = ancestor {
            if let Some(style) = Style(document, element) {
                let node_id = document.Query(element).node.Id();
                if let Some(source) = SpecifiedTimeline(style, node_id, name, false)
                    .or_else(|| SpecifiedTimeline(style, node_id, name, true))
                {
                    return Some(Some(source));
                }
                if InScope(style, name) {
                    return Some(
                        self.attachments
                            .get(&element)
                            .and_then(|map| map.get(name))
                            .cloned()
                            .flatten(),
                    );
                }
            }
            ancestor = document.FlatTreeParentElement(element);
        }
        None
    }

    // cpp: css_animations.cc:933-1018,1516-1538,1903-1917.
    pub(super) fn ComputeTimeline(
        &self,
        document: &StyleDocument,
        element: usize,
        data: &CSSAnimationData,
        index: usize,
    ) -> CSSAnimationTimeline {
        use CSSAnimationTimeline::*;
        let source = match data.GetTimeline(index) {
            StyleTimeline::Keyword(CSSValueID::kAuto) => return Document,
            StyleTimeline::Keyword(_) => return Null,
            StyleTimeline::Name(name) => match self.FindAncestorTimeline(document, element, name) {
                Some(Some(source)) => source,
                Some(None) => return Inactive,
                None => return Null,
            },
            StyleTimeline::Scroll { scroller, axis } => ScrollTimelineSource {
                node_id: document
                    .Query(if *scroller == TimelineScroller::kRoot {
                        document.Root()
                    } else {
                        element
                    })
                    .node.Id(),
                scroller: *scroller,
                axis: *axis,
                view_inset: None,
            },
            StyleTimeline::View { axis, inset } => ScrollTimelineSource {
                node_id: document.Query(element).node.Id(),
                scroller: TimelineScroller::kNearest,
                axis: *axis,
                view_inset: Some(inset.clone()),
            },
        };
        let offset = |value: &TimelineOffset| AnimationRangeOffset {
            name: value.name,
            offset: value.offset.clone(),
        };
        Scroll {
            source,
            range_start: CSSTimingData::GetRepeated(data.RangeStartList(), index)
                .as_ref()
                .map(offset),
            range_end: CSSTimingData::GetRepeated(data.RangeEndList(), index)
                .as_ref()
                .map(offset),
            auto_duration: CSSTimingData::GetRepeated(data.DurationList(), index).is_none(),
        }
    }
}
