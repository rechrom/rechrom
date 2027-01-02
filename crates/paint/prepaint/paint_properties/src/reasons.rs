//! Direct compositing reasons used by Paint property nodes.
//!
//! Source: Chromium revision 6c1d401fcca5e1b0030563a90c2f2bba168e0c15,
//! `third_party/blink/renderer/core/paint/compositing/compositing_reason_finder.{h,cc}`.

use foundation::{CompositingReason, CompositingReasonCombos, CompositingReasons};
use layout::result::FragmentKind;
use layout::object::{LayoutBox, LayoutObject};
use layout::result::FragmentPaintData;
use style_values::CSSPropertyID;
use layout::values::NodeKind;
use layout_style::style::computed_style::ComputedStyle;
use paint_artifact::paint_property_tree::PaintPropertyRole;
use std::cell::Cell;

struct DirectReasonsMemo {
    active: Cell<bool>,
    reasons: Cell<Option<(usize, CompositingReasons)>>,
}

thread_local! {
    static DIRECT_REASONS: DirectReasonsMemo = const {
        DirectReasonsMemo { active: Cell::new(false), reasons: Cell::new(None) }
    };
}

/// Source: compositing_reason_finder.cc DirectReasonsForPaintProperties
/// (`if (object.CanHaveAdditionalCompositingReasons()) reasons |=
/// object.AdditionalCompositingReasons();`), read from the live LayoutObject.
fn AdditionalCompositingReasons(object: Option<&LayoutObject>) -> CompositingReasons {
    match object {
        Some(object) if object.CanHaveAdditionalCompositingReasons() => {
            object.AdditionalCompositingReasons()
        }
        _ => CompositingReasons::new(),
    }
}

/// `To<LayoutBox>(object).NeedsAnchorPositionScrollAdjustment()`
/// (compositing_reason_finder.cc DirectReasonsForPaintProperties;
/// paint_property_tree_builder.cc NeedsPaintOffsetTranslation), read from the
/// live LayoutBox.
pub fn NeedsAnchorPositionScrollAdjustment(fragment: &FragmentPaintData) -> bool {
    fragment.GetLayoutObject().is_some_and(|object| {
        unsafe { foundation::DynamicTo::<LayoutBox>(object).as_ref() }
            .is_some_and(LayoutBox::NeedsAnchorPositionScrollAdjustment)
    })
}

/// `To<LayoutBox>(object).IsFixedToView()` (paint_property_tree_builder.cc
/// NeedsPaintOffsetTranslation and the fixed-position context switch), read
/// from the live LayoutBox. Non-box objects are never fixed to the view.
pub fn IsFixedToView(fragment: &FragmentPaintData) -> bool {
    fragment.GetLayoutObject().is_some_and(|object| {
        unsafe { foundation::DynamicTo::<LayoutBox>(object).as_ref() }
            .is_some_and(|layout_box| layout_box.IsFixedToView(std::ptr::null()))
    })
}

/// Guard returned by `CompositingReasonFinder::DirectReasonsScope`; the
/// memoized reasons never outlive one node's property build.
pub struct DirectReasonsScope(());

impl Drop for DirectReasonsScope {
    fn drop(&mut self) {
        DIRECT_REASONS.with(|memo| {
            memo.active.set(false);
            memo.reasons.set(None);
        });
    }
}

pub struct CompositingReasonFinder;

impl CompositingReasonFinder {
    /// Source: `compositing_reason_finder.cc:76-141`, over the object's live
    /// `ComputedStyle` (`object.StyleRef()`).
    fn CompositingReasonsForWillChange(style: &ComputedStyle) -> CompositingReasons {
        let mut reasons = CompositingReasons::new();
        if style.SubtreeWillChangeContents() {
            return reasons;
        }
        let will_change = |property| style.HasWillChangeProperty(property);
        for (enabled, reason) in [
            (
                will_change(CSSPropertyID::kBackdropFilter),
                CompositingReason::kWillChangeBackdropFilter,
            ),
            (will_change(CSSPropertyID::kClipPath), CompositingReason::kWillChangeClipPath),
            (will_change(CSSPropertyID::kFilter), CompositingReason::kWillChangeFilter),
            (will_change(CSSPropertyID::kMaskImage), CompositingReason::kWillChangeMask),
            (
                will_change(CSSPropertyID::kMixBlendMode),
                CompositingReason::kWillChangeMixBlendMode,
            ),
            (will_change(CSSPropertyID::kOpacity), CompositingReason::kWillChangeOpacity),
            (will_change(CSSPropertyID::kRotate), CompositingReason::kWillChangeRotate),
            (will_change(CSSPropertyID::kScale), CompositingReason::kWillChangeScale),
            (will_change(CSSPropertyID::kTranslate), CompositingReason::kWillChangeTranslate),
            (
                will_change(CSSPropertyID::kTransform)
                    || will_change(CSSPropertyID::kPerspective)
                    || will_change(CSSPropertyID::kTransformStyle),
                CompositingReason::kWillChangeTransform,
            ),
        ] {
            if enabled {
                reasons.Put(reason);
            }
        }
        if reasons.IsEmpty()
            && [
                CSSPropertyID::kOffsetPath,
                CSSPropertyID::kOffsetPosition,
                CSSPropertyID::kTop,
                CSSPropertyID::kLeft,
                CSSPropertyID::kBottom,
                CSSPropertyID::kRight,
            ]
            .into_iter()
            .any(will_change)
        {
            reasons.Put(CompositingReason::kWillChangeOther);
        }
        reasons
    }

    /// `ComputedStyle::HasCurrentOpacityAnimation()`, unless the base style
    /// holds an `!important` opacity the animation cannot override
    /// (compositing_reason_finder.cc:582-585).
    pub fn HasActiveOpacityAnimation(style: &ComputedStyle) -> bool {
        // The animation bit is almost always clear; consult the base
        // !important set only for an animating style.
        if !style.HasCurrentOpacityAnimation() {
            return false;
        }
        let base_data = style.BaseData();
        let important = if base_data.is_null() {
            std::ptr::null()
        } else {
            unsafe { &*base_data }.GetBaseImportantSet()
        };
        important.is_null() || !unsafe { &*important }.Has(CSSPropertyID::kOpacity)
    }

    /// Source: `compositing_reason_finder.cc:338-348,570-609`.
    fn CompositingReasonsForAnimation(
        fragment: &FragmentPaintData,
        style: &ComputedStyle,
    ) -> CompositingReasons {
        let mut reasons = CompositingReasons::new();
        if style.SubtreeWillChangeContents() {
            return reasons;
        }
        let is_svg_child = matches!(
            fragment.paint.SourceKind(),
            NodeKind::kSvgGroup
                | NodeKind::kSvgHiddenContainer
                | NodeKind::kSvgResourceClipper
                | NodeKind::kSvgResourceMasker
                | NodeKind::kSvgResourceGradient
                | NodeKind::kSvgResourcePattern
                | NodeKind::kSvgResourceFilter
                | NodeKind::kSvgResourceMarker
                | NodeKind::kSvgForeignObject
                | NodeKind::kSvgText
                | NodeKind::kSvgInline
                | NodeKind::kSvgTSpan
                | NodeKind::kSvgTextPath
                | NodeKind::kSvgShape
                | NodeKind::kSvgImage
        );
        let supports_transform_animation = if is_svg_child {
            !fragment.GetLayoutObject().is_some_and(LayoutObject::IsSVGHiddenContainer)
                && !fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutInline)
                && fragment.ViewKind() == FragmentKind::kBox
        } else {
            fragment.ViewKind() == FragmentKind::kBox
        };
        for (enabled, reason) in [
            (
                style.HasCurrentTransformAnimation() && supports_transform_animation,
                CompositingReason::kActiveTransformAnimation,
            ),
            (
                style.HasCurrentScaleAnimation() && supports_transform_animation,
                CompositingReason::kActiveScaleAnimation,
            ),
            (
                style.HasCurrentRotateAnimation() && supports_transform_animation,
                CompositingReason::kActiveRotateAnimation,
            ),
            (
                style.HasCurrentTranslateAnimation() && supports_transform_animation,
                CompositingReason::kActiveTranslateAnimation,
            ),
            (
                Self::HasActiveOpacityAnimation(style),
                CompositingReason::kActiveOpacityAnimation,
            ),
            (
                style.HasCurrentFilterAnimation(),
                CompositingReason::kActiveFilterAnimation,
            ),
            (
                style.HasCurrentBackdropFilterAnimation(),
                CompositingReason::kActiveBackdropFilterAnimation,
            ),
        ] {
            if enabled {
                reasons.Put(reason);
            }
        }
        reasons
    }

    /// Source: `compositing_reason_finder.cc:541-568`.
    pub fn PotentialCompositingReasonsFor3DTransform(style: &ComputedStyle) -> CompositingReasons {
        use layout_style::style::compositing_reason_facts::{
            Potential3DCompositingReasons, Potential3DTransformFacts,
        };
        let transform = style.Transform();
        let has_3d_operation = transform.HasNonPerspective3DOperation();
        // SAFETY: the individual transform values are owned by `style`.
        let (translate, rotate, scale) = unsafe {
            (
                style.Translate().as_ref().is_some_and(|value| value.Z() != 0.0),
                style
                    .Rotate()
                    .as_ref()
                    .is_some_and(|value| value.X() != 0.0 || value.Y() != 0.0),
                style.Scale().as_ref().is_some_and(|value| value.Z() != 1.0),
            )
        };
        Potential3DCompositingReasons(Potential3DTransformFacts {
            nontrivial_transform: has_3d_operation && transform.HasNonTrivial3DComponent(),
            trivial_transform: has_3d_operation && !transform.HasNonTrivial3DComponent(),
            translate,
            rotate,
            scale,
        })
    }

    /// Supported portion of
    /// `CompositingReasonFinder::DirectReasonsForPaintProperties`, source
    /// `compositing_reason_finder.cc:380-502`.
    ///
    /// Frame-tree, ViewTransition, ElementCapture, PaintLayer 3D-descendant
    /// and platform overscroll branches remain unsupported at the Layout/Paint
    /// boundary and therefore contribute no guessed reasons.
    pub fn DirectReasonsForPaintProperties(fragment: &FragmentPaintData) -> CompositingReasons {
        let key = fragment as *const FragmentPaintData as usize;
        if let Some((cached, reasons)) = DIRECT_REASONS.with(|memo| memo.reasons.get()) {
            if cached == key {
                return reasons;
            }
        }
        let reasons = Self::ComputeDirectReasonsForPaintProperties(fragment);
        DIRECT_REASONS.with(|memo| {
            if memo.active.get() {
                memo.reasons.set(Some((key, reasons)));
            }
        });
        reasons
    }

    /// Source: paint_property_tree_builder.cc stores
    /// `full_context_.direct_compositing_reasons` once per object before the
    /// transform/effect/filter updates consume it. While this scope is alive
    /// (one node's property build), repeated queries for the same fragment
    /// reuse that single computation.
    pub fn DirectReasonsScope() -> DirectReasonsScope {
        DIRECT_REASONS.with(|memo| {
            memo.active.set(true);
            memo.reasons.set(None);
        });
        DirectReasonsScope(())
    }

    fn ComputeDirectReasonsForPaintProperties(fragment: &FragmentPaintData) -> CompositingReasons {
        if fragment.GetLayoutObject().is_some_and(LayoutObject::IsPrintingForLayout) {
            return CompositingReasons::new();
        }
        // Source: compositing_reason_finder.cc:380-388 reads
        // `object.StyleRef()`. A slot without a live style (a hand-built
        // fixture) has no style-driven reasons.
        let Some(style) = fragment.paint.HasSource().then(|| fragment.Style()).flatten() else {
            return AdditionalCompositingReasons(fragment.GetLayoutObject());
        };
        let mut reasons = Self::CompositingReasonsForAnimation(fragment, style);
        reasons.PutAll(Self::CompositingReasonsForWillChange(style));
        reasons.PutAll(Self::PotentialCompositingReasonsFor3DTransform(style));
        reasons.PutAll(AdditionalCompositingReasons(fragment.GetLayoutObject()));
        if fragment.GetLayoutObject().is_some_and(LayoutObject::IsGlobalRootScroller) {
            reasons.Put(CompositingReason::kRootScroller);
        }
        // CompositingReasonsForScrollDependentPosition
        // (compositing_reason_finder.cc:325-333): only a sticky box whose live
        // StickyConstraints move with scrolling
        // (HasScrollDependentOffset) is composited.
        if fragment
            .GetLayoutObject()
            .is_some_and(LayoutObject::HasStickyScrollDependentOffset)
        {
            reasons.Put(CompositingReason::kStickyPosition);
        }
        if NeedsAnchorPositionScrollAdjustment(fragment) {
            reasons.Put(CompositingReason::kAnchorPosition);
        }
        if style.HasBackdropFilter() {
            reasons.Put(CompositingReason::kBackdropFilter);
        }
        static DIAG_WILL_CHANGE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *DIAG_WILL_CHANGE.get_or_init(|| std::env::var_os("RECHROM_DIAG_WILL_CHANGE").is_some())
            && (style.HasWillChangeAnyTransformProperty()
                || style.HasWillChangeProperty(CSSPropertyID::kOpacity)
                || style.HasWillChangeProperty(CSSPropertyID::kFilter))
        {
            eprintln!(
                "will-change-prepaint offset=({}, {}) size=({}, {}) source={} establishes={} transform={} transform-property={} opacity={} filter={} reasons={:?}",
                fragment.offset.x,
                fragment.offset.y,
                fragment.ViewSize().width,
                fragment.ViewSize().height,
                fragment.paint.HasSource(),
                fragment.ViewEstablishesPaintState(),
                style.HasWillChangeAnyTransformProperty(),
                style.HasWillChangeProperty(CSSPropertyID::kTransform),
                style.HasWillChangeProperty(CSSPropertyID::kOpacity),
                style.HasWillChangeProperty(CSSPropertyID::kFilter),
                reasons,
            );
        }
        reasons
    }

    pub fn TransformReasons(
        fragment: &FragmentPaintData,
        role: PaintPropertyRole,
        // Unused: the StickyTranslation reason no longer follows whether a
        // compositor sticky constraint was built (that constraint is built
        // because of the reason, paint_property_tree_builder.cc
        // UpdateStickyTranslation).
        _has_sticky_constraint: bool,
    ) -> CompositingReasons {
        let direct = Self::DirectReasonsForPaintProperties(fragment);
        if role == PaintPropertyRole::StickyTranslation {
            // UpdateStickyTranslation: state.direct_compositing_reasons =
            // Intersection(full_context_.direct_compositing_reasons,
            // {kStickyPosition}).
            return direct.Intersection(CompositingReasons::FromReason(
                CompositingReason::kStickyPosition,
            ));
        }
        let accepted = match role {
            PaintPropertyRole::PaintOffsetTranslation => {
                CompositingReasonCombos::kDirectReasonsForPaintOffsetTranslationProperty
            }
            PaintPropertyRole::Translate => {
                CompositingReasonCombos::kDirectReasonsForTranslateProperty
            }
            PaintPropertyRole::Rotate => CompositingReasonCombos::kDirectReasonsForRotateProperty,
            PaintPropertyRole::Scale => CompositingReasonCombos::kDirectReasonsForScaleProperty,
            PaintPropertyRole::Transform | PaintPropertyRole::SvgLocalTransform => {
                CompositingReasonCombos::kDirectReasonsForTransformProperty
            }
            PaintPropertyRole::ScrollTranslation => {
                CompositingReasonCombos::kDirectReasonsForScrollTranslationProperty
            }
            _ => CompositingReasons::new(),
        };
        direct.Intersection(accepted)
    }

    pub fn EffectReasons(fragment: &FragmentPaintData) -> CompositingReasons {
        Self::DirectReasonsForPaintProperties(fragment)
            .Intersection(CompositingReasonCombos::kDirectReasonsForEffectProperty)
    }

    /// PaintPropertyTreeBuilder::UpdateEffect (paint_property_tree_builder.cc:
    /// 2286-2302). A backdrop mask needs its own picture layer so the render
    /// pass can sample its alpha when applying the backdrop filter.
    pub fn MaskReasons(fragment: &FragmentPaintData) -> CompositingReasons {
        if Self::DirectReasonsForPaintProperties(fragment)
            .Intersection(CompositingReasonCombos::kDirectReasonsForBackdropFilter)
            .IsEmpty()
        {
            CompositingReasons::new()
        } else {
            CompositingReasons::FromReason(CompositingReason::kBackdropFilterMask)
        }
    }

    pub fn FilterReasons(fragment: &FragmentPaintData) -> CompositingReasons {
        Self::DirectReasonsForPaintProperties(fragment)
            .Intersection(CompositingReasonCombos::kDirectReasonsForFilterProperty)
    }

    pub fn AdditionalEffectCompositingTrigger(fragment: &FragmentPaintData) -> CompositingReasons {
        Self::DirectReasonsForPaintProperties(fragment)
            .Intersection(CompositingReasonCombos::kAdditionalEffectCompositingTrigger)
    }

    /// Source: `compositing_reason_finder.cc:504-539`.
    pub fn ShouldForcePreferCompositingToLCDText(
        fragment: &FragmentPaintData,
        reasons_except_scrolling: CompositingReasons,
    ) -> bool {
        if fragment.GetLayoutObject().is_some_and(|object| object.CanvasDrawElementEnabledForLayout() && object.IsInCanvasSubtree()) {
            return false;
        }
        if !reasons_except_scrolling.IsEmpty() {
            return true;
        }
        if fragment.Style().is_some_and(|style| {
            style.HasWillChangeScrollPosition()
                || style.BackfaceVisibility() == style_values::EBackfaceVisibility::kHidden
        }) {
            return true;
        }
        // Every Page is an independent local root in Rechrom. The source's
        // owner/document/body fallback is only needed for embedded frame trees.
        fragment.GetLayoutObject().is_some_and(LayoutObject::IsLayoutView)
    }

    /// Overlay scrollbar opacity is always compositor animated.
    /// Source: `paint_property_tree_builder.cc:3706-3726`.
    pub fn ActiveOpacityAnimation() -> CompositingReasons {
        CompositingReasons::FromReason(CompositingReason::kActiveOpacityAnimation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn property_roles_receive_only_their_source_reason_subset() {
        let mut fragment = FragmentPaintData::default();

        let transform = CompositingReasonFinder::TransformReasons(
            &fragment,
            PaintPropertyRole::Transform,
            false,
        );
        assert!(transform.Has(CompositingReason::kWillChangeTransform));
        assert!(!transform.Has(CompositingReason::kWillChangeOpacity));

        let translate = CompositingReasonFinder::TransformReasons(
            &fragment,
            PaintPropertyRole::Translate,
            false,
        );
        assert!(translate.Has(CompositingReason::kWillChangeTranslate));
        assert!(!translate.Has(CompositingReason::kWillChangeRotate));
        let rotate =
            CompositingReasonFinder::TransformReasons(&fragment, PaintPropertyRole::Rotate, false);
        assert!(rotate.Has(CompositingReason::kWillChangeRotate));
        let scale =
            CompositingReasonFinder::TransformReasons(&fragment, PaintPropertyRole::Scale, false);
        assert!(scale.Has(CompositingReason::kWillChangeScale));

        let effect = CompositingReasonFinder::EffectReasons(&fragment);
        assert!(effect.Has(CompositingReason::kWillChangeOpacity));
        assert!(!effect.Has(CompositingReason::kWillChangeTransform));

        let filter = CompositingReasonFinder::FilterReasons(&fragment);
        assert!(filter.Has(CompositingReason::kActiveFilterAnimation));

        fragment
            .paint
            .additional_compositing_reasons
            .Put(CompositingReason::kOverflowScrolling);
        let scroll = CompositingReasonFinder::TransformReasons(
            &fragment,
            PaintPropertyRole::ScrollTranslation,
            false,
        );
        assert!(scroll.Has(CompositingReason::kOverflowScrolling));
    }

    #[test]
    #[ignore = "TODO(LB-fixture): needs a live source style"]
    fn lcd_preference_honors_canvas_and_scroll_hints() {
        let mut fragment = FragmentPaintData::default();
        fragment.paint.canvas_draw_element_enabled = true;
        fragment.paint.is_in_canvas_subtree = true;
        assert!(
            !CompositingReasonFinder::ShouldForcePreferCompositingToLCDText(
                &fragment,
                CompositingReasons::FromReason(CompositingReason::kWillChangeOpacity),
            )
        );

        fragment.paint.is_in_canvas_subtree = false;
        assert!(
            CompositingReasonFinder::ShouldForcePreferCompositingToLCDText(
                &fragment,
                CompositingReasons::new(),
            )
        );
    }
}
