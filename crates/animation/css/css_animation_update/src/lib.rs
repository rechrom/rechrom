#![allow(non_snake_case)]

//! CSSAnimations::CalculateAnimationUpdate publishes these values after
//! recalc. The frame passes the same update to its selected animation engine.
//! Playback, timeline sampling and compositor planning stay with the consumer.
use cssom::CSSDeclaration;

/// Stable CSS animation identity. Chromium keys CSSAnimationUpdate entries by
/// the originating element and animation-list position; the animation name is
/// data and changing it replaces the effect at this key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CSSAnimationKey {
    pub node_id: u64,
    pub list_index: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSPlaybackDirection {
    Normal,
    Reverse,
    Alternate,
    AlternateReverse,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSFillMode {
    None,
    Forwards,
    Backwards,
    Both,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CSSPlayState {
    Running,
    Paused,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CSSTimingFunction {
    Linear,
    CubicBezier([f64; 4]),
    Steps { count: u32, jump_at_start: bool },
}

impl Default for CSSTimingFunction {
    fn default() -> Self {
        Self::Linear
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CSSAnimationTiming {
    pub delay: f64,
    pub duration: f64,
    pub iterations: f64,
    pub direction: CSSPlaybackDirection,
    pub fill: CSSFillMode,
    pub play_state: CSSPlayState,
    pub easing: CSSTimingFunction,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CSSKeyframe {
    pub offset: f64,
    pub declarations: Vec<CSSDeclaration>,
}

/// CSSAnimations::ComputeTimeline (css_animations.cc:1516-1538).
#[derive(Clone, Debug, PartialEq)]
pub enum CSSAnimationTimeline {
    Document,
    Null,
    Inactive,
    Scroll {
        source: ScrollTimelineSource,
        range_start: Option<AnimationRangeOffset>,
        range_end: Option<AnimationRangeOffset>,
        auto_duration: bool,
    },
}

/// TimelineOffset (timeline_offset.h:22-46). Preserve the typed name until
/// the view's crossing distances and the scroll limits have been sampled.
#[derive(Clone, Debug, PartialEq)]
pub struct AnimationRangeOffset {
    pub name: style_values::TimelineNamedRange,
    pub offset: foundation::Length,
}

/// CSSScrollTimelineOptions / CSSViewTimelineOptions (css_animations.cc:
/// 933-1018). A view uses the subject as its reference element and resolves
/// the nearest scroller. The insets distinguish view() from scroll(nearest).
#[derive(Clone, Debug, PartialEq)]
pub struct ScrollTimelineSource {
    pub node_id: u64,
    pub scroller: style_values::TimelineScroller,
    pub axis: style_values::TimelineAxis,
    pub view_inset: Option<style_values::TimelineInset>,
}

impl ScrollTimelineSource {
    // Index by reference element and direction. Compare the actual inset
    // lengths (including calc()) only among views of the same subject.
    pub fn Key(
        &self,
    ) -> (
        u64,
        style_values::TimelineScroller,
        style_values::TimelineAxis,
    ) {
        (self.node_id, self.scroller, self.axis)
    }

    pub fn IndexIn(&self, sources: &[Self]) -> Option<usize> {
        let key = self.Key();
        let first = sources.partition_point(|other| other.Key() < key);
        sources[first..]
            .iter()
            .take_while(|other| other.Key() == key)
            .position(|other| other == self)
            .map(|index| first + index)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct CSSAnimationDefinition {
    pub key: CSSAnimationKey,
    pub name: String,
    pub timeline: CSSAnimationTimeline,
    pub timing: CSSAnimationTiming,
    pub keyframes: Vec<CSSKeyframe>,
}

/// One element's part of a CSSAnimationUpdate
/// (core/animation/css/css_animation_update.h), computed by Style's
/// CSSAnimations::CalculateAnimationUpdate when the element's style recalc
/// changed its animation list or its @keyframes rule: the element's complete
/// CSS animation list, in animation-name order. An empty list cancels every
/// CSS animation of the element (CSSAnimations::Cancel).
#[derive(Clone, Debug, PartialEq)]
pub struct ElementCSSAnimationUpdate {
    pub node_id: u64,
    pub animations: Vec<CSSAnimationDefinition>,
}

/// The pending CSSAnimationUpdates of one style update, applied after it by
/// `AnimationMutation::ApplyCSSAnimationUpdate`
/// (CSSAnimations::MaybeApplyPendingUpdate, run from
/// PostStyleUpdateScope::ApplyAnimations, post_style_update_scope.cc).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CSSAnimationUpdate {
    pub elements: Vec<ElementCSSAnimationUpdate>,
    /// The transition half (CSSAnimationUpdate's new / cancelled
    /// transitions), per element whose before-change and after-change
    /// styles differ or which left the document.
    pub transitions: Vec<ElementCSSTransitionUpdate>,
}

impl CSSAnimationUpdate {
    pub fn IsEmpty(&self) -> bool {
        self.elements.is_empty() && self.transitions.is_empty()
    }
}

/// The timing CSSTransitionData::ConvertToTiming gives one transition-list
/// entry: delay and duration in seconds, and the easing.
#[derive(Clone, Debug, PartialEq)]
pub struct CSSTransitionTiming {
    pub delay: f64,
    pub duration: f64,
    pub easing: CSSTimingFunction,
}

/// Blink core/animation/property_handle.h:29-65. Style has already
/// resolved aliases and logical properties. Keep the physical ID across
/// the style/animation boundary and the canonical name for interpolation
/// and the animation's position in composite order.
#[derive(Clone, Debug, Eq)]
pub struct PropertyHandle {
    name: std::borrow::Cow<'static, str>,
    id: style_values::CSSPropertyID,
}

impl PropertyHandle {
    pub fn CSSProperty(id: style_values::CSSPropertyID, name: &'static str) -> Self {
        debug_assert_ne!(id, style_values::CSSPropertyID::kInvalid);
        debug_assert_ne!(id, style_values::CSSPropertyID::kVariable);
        Self {
            name: name.into(),
            id,
        }
    }

    pub fn CustomProperty(name: String) -> Self {
        Self {
            name: name.into(),
            id: style_values::CSSPropertyID::kVariable,
        }
    }

    pub fn Name(&self) -> &str {
        &self.name
    }
}

impl PartialEq for PropertyHandle {
    // PropertyHandle::operator== (core/animation/property_handle.cc:11-23).
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && (self.id != style_values::CSSPropertyID::kVariable || self.name == other.name)
    }
}

impl foundation::hash_table::HashTableKey for PropertyHandle {
    // PropertyHandle::GetHash (core/animation/property_handle.cc:25-33).
    fn GetHash(&self) -> u32 {
        if self.id == style_values::CSSPropertyID::kVariable {
            foundation::AtomicString::from_str(self.Name()).Hash()
        } else {
            self.id as u32
        }
    }
}

/// One property of CSSAnimations::CalculateTransitionUpdateForPropertyHandle
/// whose before-change and after-change computed values differ.
#[derive(Clone, Debug, PartialEq)]
pub struct CSSTransitionPropertyUpdate {
    pub property: PropertyHandle,
    /// The property's computed value in the before-change style, without
    /// running transitions (the old style's base computed style).
    pub before: String,
    /// The property's computed value in the after-change style.
    pub after: String,
    /// The transition-list entry's timing; `None` when the element has no
    /// CSSTransitionData ("transition: all 0s"), which cancels a running
    /// transition but starts none (css_animations.cc:2607-2611).
    pub timing: Option<CSSTransitionTiming>,
    /// transition-behavior: allow-discrete.
    pub allow_discrete: bool,
}

/// One element's part of the CSSAnimationUpdate's transition half, computed
/// by Style's CSSAnimations::CalculateTransitionUpdate.
#[derive(Clone, Debug, PartialEq)]
pub struct ElementCSSTransitionUpdate {
    pub node_id: u64,
    /// The changed properties, in transition-property order (a later entry
    /// for the same property wins).
    pub properties: Vec<CSSTransitionPropertyUpdate>,
    /// The properties the transition-property list names
    /// (css_animations.cc:3064-3073): a running transition of a property not
    /// in the list is cancelled. `None` when an entry was `all` (or the
    /// update could not compute the list), which cancels nothing.
    pub listed_properties: Option<Vec<String>>,
}
