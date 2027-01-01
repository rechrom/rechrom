//! Blink core/layout/mathml/math_under_over_layout_algorithm.cc.
//! Stacked limits share an inline stretch target. An outer stretch
//! constraint applies only to the nucleus.
use crate::{
    algorithm::Base,
    child::{Child, InFlow, Target},
    metrics::MathMetrics,
    operator,
    scripts::Scripts,
};
use font_engine::shaping::{MathConstants::*, StretchAxis};
use foundation::LayoutUnit;
use layout_base::internal::{block_node::BlockNode, constraint_space::LayoutResultCacheSlot};

// math_under_over_layout_algorithm.cc:18-135. Large operators and
// horizontal stretch stacks have baseline constraints. Ordinary bars
// use accent attributes, extra ink clearance and the x-height fallback.
#[derive(Default)]
struct Parameters {
    under_gap: LayoutUnit,
    over_gap: LayoutUnit,
    drop: Option<LayoutUnit>,
    rise: Option<LayoutUnit>,
    below: LayoutUnit,
    above: LayoutUnit,
    accent_height: Option<LayoutUnit>,
}

impl Parameters {
    fn new(base: &Base, nucleus: &BlockNode) -> Self {
        let font = MathMetrics::new(base.Style());
        let get = |key, fallback| LayoutUnit::from_f32(font.Constant(key).unwrap_or(fallback));
        if let Some(op) = operator::Core(nucleus) {
            if op.large {
                return Self {
                    under_gap: get(kLowerLimitGapMin, 0.),
                    over_gap: get(kUpperLimitGapMin, 0.),
                    drop: Some(get(kLowerLimitBaselineDropMin, 0.)),
                    rise: Some(get(kUpperLimitBaselineRiseMin, 0.)),
                    ..Self::default()
                };
            }
            if op.stretchy && op.axis == StretchAxis::Horizontal {
                return Self {
                    under_gap: get(kStretchStackGapBelowMin, 0.),
                    over_gap: get(kStretchStackGapAboveMin, 0.),
                    drop: Some(get(kStretchStackBottomShiftDown, 0.)),
                    rise: Some(get(kStretchStackTopShiftUp, 0.)),
                    ..Self::default()
                };
            }
        }
        let rule = font.RuleThicknessFallback();
        let element = base.Node().GetDOMNode().expect("MathML limits");
        let accent = |name| {
            element
                .Data()
                .FindAttribute(name)
                .is_some_and(|attr| attr.value.eq_ignore_ascii_case("true"))
        };
        Self {
            under_gap: if accent("accentunder") {
                LayoutUnit::new()
            } else {
                get(kUnderbarVerticalGap, 3. * rule)
            },
            over_gap: get(kOverbarVerticalGap, 3. * rule),
            below: get(kUnderbarExtraDescender, rule),
            above: get(kOverbarExtraAscender, rule),
            accent_height: accent("accent").then(|| get(kAccentBaseHeight, font.XHeight() / 2.)),
            ..Self::default()
        }
    }
}

// math_under_over_layout_algorithm.cc:217-290. If every item stretches,
// measure at zero, excluding a nucleus whose target is already supplied.
fn InlineTarget(base: &Base, inherited: Target) -> Target {
    let stretches =
        |node: &BlockNode| operator::StretchDirection(node) == Some(StretchAxis::Horizontal);
    let width =
        |node, target| Child::Layout(base, &node, LayoutResultCacheSlot::kMeasure, target).width;
    let size = InFlow(base.Node())
        .filter(|node| !stretches(node))
        .map(|node| width(node, Target::None))
        .max()
        .unwrap_or_else(|| {
            let skip = usize::from(!matches!(inherited, Target::None));
            InFlow(base.Node())
                .skip(skip)
                .map(|node| width(node, Target::Inline(LayoutUnit::new())))
                .max()
                .unwrap_or_default()
        });
    Target::Inline(size)
}

// math_under_over_layout_algorithm.cc:185-400. Add fragments in paint
// order. The baseline comes from the nucleus, excluding its top margin.
pub(super) fn Layout(base: &mut Base, scripts: &Scripts) -> (LayoutUnit, LayoutUnit) {
    let pair = &scripts.pairs[0];
    let parameters = Parameters::new(base, &scripts.nucleus);
    let inherited = Target::Inherited(base);
    let target = InlineTarget(base, inherited);
    let nucleus_target = if matches!(inherited, Target::None) {
        target
    } else {
        inherited
    };
    let layout = |base: &Base, node, target: Target| {
        Child::Layout(
            base,
            node,
            LayoutResultCacheSlot::kLayout,
            target.ForChild(node),
        )
    };
    let nucleus = layout(base, &scripts.nucleus, nucleus_target);
    let baseline = nucleus.ascent - nucleus.margins.block_start;
    let edges = *base.BorderScrollbarPadding();
    let mut ascent = LayoutUnit::new();
    if let Some(node) = &pair.sup {
        let over = layout(base, node, target);
        ascent += parameters.above + over.margins.block_start;
        over.PlaceCentered(base, edges.block_start + ascent);
        let gap = parameters
            .accent_height
            .map_or(parameters.over_gap, |height| {
                (height - baseline).ClampNegativeToZero()
            });
        let height = over.height + gap;
        ascent += parameters.rise.map_or(height, |rise| {
            height.max(over.ascent - over.margins.block_start + rise)
        });
        ascent += over.margins.block_end;
    }
    ascent += nucleus.margins.block_start;
    nucleus.PlaceCentered(base, edges.block_start + ascent);
    ascent = (ascent + baseline).ClampNegativeToZero() + edges.block_start;
    let mut descent = nucleus.Descent();
    if let Some(node) = &pair.sub {
        let under = layout(base, node, target);
        let under_baseline = under.ascent - under.margins.block_start;
        descent += under.margins.block_start;
        let gap = parameters.under_gap;
        descent += parameters
            .drop
            .map_or(gap, |drop| gap.max(drop - under_baseline));
        under.PlaceCentered(base, ascent + descent);
        descent += under.height + parameters.below + under.margins.block_end;
    }
    descent = descent.ClampNegativeToZero() + edges.block_end;
    (ascent, ascent + descent)
}
