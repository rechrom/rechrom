//! Blink core/layout/mathml/math_scripts_layout_algorithm.cc.
//! Postscript columns come first in the DOM. Prescripts precede the
//! nucleus in the fragment tree and use end alignment within each pair.
use crate::{
    algorithm::Base,
    child::{self, Child, InFlow, Target},
    metrics::MathMetrics,
    operator,
};
use font_engine::shaping::MathConstants::*;
use foundation::LayoutUnit;
use layout_base::internal::{
    block_node::BlockNode,
    constraint_space::LayoutResultCacheSlot,
    length_utils::CalculateMinMaxSizesIgnoringChildren,
    mathml_node_metadata::MathScriptType::{self, *},
    min_max_sizes::{MinMaxSizes, MinMaxSizesResult},
};
use layout_geometry::geometry::logical_offset::LogicalOffset;
use style_values::{EMathShift, EMathStyle};

pub(super) struct Pair<T> {
    pub sub: Option<T>,
    pub sup: Option<T>,
}

impl<T> Pair<T> {
    fn Both(&self) -> (&T, &T) {
        self.sub
            .as_ref()
            .zip(self.sup.as_ref())
            .expect("validated script pair")
    }
}

pub(super) struct Scripts {
    pub nucleus: BlockNode,
    pub pairs: Vec<Pair<BlockNode>>,
    kind: MathScriptType,
    prescripts: Option<(usize, BlockNode)>,
}

fn IsDelimiter(node: &BlockNode) -> bool {
    node.GetDOMNode()
        .is_some_and(|e| e.IsMathMLElement() && e.LocalName() == "mprescripts")
}

impl Scripts {
    // math_layout_utils.cc:96-140 and math_scripts_layout_algorithm.cc:95-175.
    // Validate while pairing. A missing slot in mmultiscripts is invalid.
    // An explicit <none> still has a fragment and occupies one slot.
    pub fn Parse(node: &BlockNode, kind: MathScriptType) -> Option<Self> {
        let mut children = InFlow(node);
        let nucleus = children.next()?;
        let mut pairs = Vec::new();
        let mut prescripts = None;
        if kind == kMultiscripts {
            if IsDelimiter(&nucleus) {
                return None;
            }
            while let Some(sub) = children.next() {
                if IsDelimiter(&sub) {
                    if prescripts.is_some() {
                        return None;
                    }
                    prescripts = Some((pairs.len(), sub));
                    continue;
                }
                let sup = children.next().filter(|item| !IsDelimiter(item))?;
                pairs.push(Pair {
                    sub: Some(sub),
                    sup: Some(sup),
                });
            }
        } else {
            let sub = if matches!(kind, kSuper | kOver) {
                None
            } else {
                Some(children.next()?)
            };
            let sup = if matches!(kind, kSub | kUnder) {
                None
            } else {
                Some(children.next()?)
            };
            if children.next().is_some() {
                return None;
            }
            pairs.push(Pair { sub, sup });
        }
        Some(Self {
            nucleus,
            pairs,
            kind,
            prescripts,
        })
    }

    // math_layout_utils.cc:226-235. Only the embellished core can move limits.
    pub fn Stacked(&self, node: &BlockNode) -> bool {
        self.kind.IsUnderOver()
            && (node.Style().MathStyle() == EMathStyle::kNormal
                || !operator::Core(&self.nucleus).is_some_and(|op| op.movable_limits))
    }
}

fn Space(base: &Base) -> LayoutUnit {
    LayoutUnit::from_f32(
        MathMetrics::new(base.Style())
            .Constant(kSpaceAfterScript)
            .unwrap_or((base.Style().FontSize() / 5) as f32),
    )
}

// math_scripts_layout_algorithm.cc:417-501. The intrinsic pass has no
// italic correction. Blink carries the widest pair across columns here.
pub(super) fn Measure(base: &Base, scripts: &Scripts) -> MinMaxSizesResult {
    let edges = base.BorderScrollbarPadding();
    if let Some(result) = CalculateMinMaxSizesIgnoringChildren(base.Node(), edges) {
        return result;
    }
    let nucleus = child::Measure(base, &scripts.nucleus);
    let mut result = MinMaxSizesResult::new(nucleus.sizes, nucleus.depends_on_block_constraints);
    let space = Space(base);
    let mut widest = MinMaxSizes::default();
    for pair in &scripts.pairs {
        for node in pair.sub.iter().chain(&pair.sup) {
            let contribution = child::Measure(base, node);
            result.depends_on_block_constraints |= contribution.depends_on_block_constraints;
            if pair.sub.is_some() && pair.sup.is_some() {
                widest.Encompass(&contribution.sizes);
            } else {
                widest = contribution.sizes;
            }
        }
        result.sizes += widest;
        result.sizes += space;
    }
    result.sizes += edges.InlineSum();
    result
}

#[derive(Default)]
struct Shifts {
    down: LayoutUnit,
    up: LayoutUnit,
    ascent: LayoutUnit,
    descent: LayoutUnit,
}

// math_scripts_layout_algorithm.cc:29-85,177-266. All columns share the
// largest required shifts. Within a pair, raise the superscript up to its
// bottom limit first, then lower the subscript to satisfy the minimum gap.
fn VerticalMetrics(
    base: &Base,
    kind: MathScriptType,
    nucleus: &Child,
    pairs: &[Pair<Child>],
) -> Shifts {
    let font = MathMetrics::new(base.Style());
    let x = font.XHeight();
    let get = |key, fallback| LayoutUnit::from_f32(font.Constant(key).unwrap_or(fallback));
    let down = get(kSubscriptShiftDown, x / 3.)
        .max(nucleus.Descent() + get(kSubscriptBaselineDropMin, x / 2.));
    // The compact munderover branch in Blink uses the uncramped value.
    let up_key = if kind != kUnderOver && base.Style().MathShift() == EMathShift::kCompact {
        kSuperscriptShiftUpCramped
    } else {
        kSuperscriptShiftUp
    };
    let up = get(up_key, x).max(nucleus.ascent - get(kSuperscriptBaselineDropMax, x / 2.));
    let top_max = get(kSubscriptTopMax, 4. * x / 5.);
    let bottom_min = get(kSuperscriptBottomMin, x / 4.);
    let mut shifts = Shifts::default();
    match kind {
        kSub | kUnder => {
            let sub = pairs[0].sub.as_ref().expect("one subscript");
            shifts.down = down.max(sub.ascent - top_max);
            shifts.descent = sub.Descent();
            return shifts;
        }
        kSuper | kOver => {
            let sup = pairs[0].sup.as_ref().expect("one superscript");
            shifts.up = up.max(bottom_min + sup.Descent());
            shifts.ascent = sup.ascent;
            return shifts;
        }
        kMultiscripts | kSubSup => {
            // Even an empty list of pairs contributes the initial shifts.
            shifts.up = up;
            shifts.down = down;
        }
        kUnderOver => {}
    }
    let bottom_max = get(kSuperscriptBottomMaxWithSubscript, 4. * x / 5.);
    let gap_min = get(kSubSuperscriptGapMin, (base.Style().FontSize() / 5) as f32);
    for pair in pairs {
        let (sub, sup) = pair.Both();
        shifts.descent = shifts.descent.max(sub.Descent());
        shifts.ascent = shifts.ascent.max(sup.ascent);
        let lower = down.max(sub.ascent - top_max);
        let raise = up.max(bottom_min + sup.Descent());
        let bottom = raise - sup.Descent();
        let gap = lower - sub.ascent + bottom;
        let missing = (gap_min - gap).ClampNegativeToZero();
        let lift = missing.min((bottom_max - bottom).ClampNegativeToZero());
        shifts.up = shifts.up.max(raise + lift);
        shifts.down = shifts.down.max(lower + (missing - lift));
    }
    shifts
}

// math_scripts_layout_algorithm.cc:268-415. Advance by the actual column
// width. Only postscripts on the lower baseline use the italic correction.
pub(super) fn Layout(base: &mut Base, scripts: &Scripts) -> (LayoutUnit, LayoutUnit) {
    let layout = |node| Child::Layout(base, node, LayoutResultCacheSlot::kLayout, Target::None);
    let delimiter = scripts.prescripts.as_ref().map(|(_, node)| layout(node));
    let pairs: Vec<_> = scripts
        .pairs
        .iter()
        .map(|pair| Pair {
            sub: pair.sub.as_ref().map(layout),
            sup: pair.sup.as_ref().map(layout),
        })
        .collect();
    let nucleus = layout(&scripts.nucleus);
    let shifts = VerticalMetrics(base, scripts.kind, &nucleus, &pairs);
    let edges = *base.BorderScrollbarPadding();
    let ascent = (shifts.ascent + shifts.up)
        .max(nucleus.ascent)
        .ClampNegativeToZero()
        + edges.block_start;
    let descent = (shifts.descent + shifts.down)
        .max(nucleus.Descent())
        .ClampNegativeToZero()
        + edges.block_end;
    let correction = nucleus.width.min(nucleus.ItalicCorrection());
    let space = Space(base);
    let mut inline = edges.inline_start;
    let first_pre = scripts
        .prescripts
        .as_ref()
        .map_or(pairs.len(), |(index, _)| *index);
    let (post, pre) = pairs.split_at(first_pre);
    let place = |base: &mut Base, child: &Child, start, shift: LayoutUnit| {
        child.Place(
            base,
            LogicalOffset::new(
                start,
                ascent + shift - child.ascent + child.margins.block_start,
            ),
        );
    };
    for pair in pre {
        let (sub, sup) = pair.Both();
        inline += space + sub.width.max(sup.width);
        for (child, shift) in [(sub, shifts.down), (sup, -shifts.up)] {
            place(
                base,
                child,
                inline - child.width + child.margins.inline_start,
                shift,
            );
        }
    }
    inline += nucleus.margins.inline_start;
    place(base, &nucleus, inline, LayoutUnit::new());
    if let Some(marker) = delimiter {
        place(base, &marker, inline, LayoutUnit::new());
    }
    inline += nucleus.width + nucleus.margins.inline_end;
    for pair in post {
        let mut width = LayoutUnit::new();
        if let Some(sub) = &pair.sub {
            let start = (inline + sub.margins.inline_start - correction).ClampNegativeToZero();
            place(base, sub, start, shifts.down);
            width = sub.width;
        }
        if let Some(sup) = &pair.sup {
            place(base, sup, inline + sup.margins.inline_start, -shifts.up);
            width = width.max(sup.width);
        }
        inline += space + width;
    }
    (ascent, ascent + descent)
}
