//! The default DOM marker and a cascaded ::marker share the same adjustment.
#![allow(non_snake_case)]
use super::computed_style::{ComputedStyle, ComputedStyleBuilder};
use crate::css::white_space::EWhiteSpace;
use foundation::{keywords, LayoutUnit, Length, LogicalToPhysicalSetter};
use style_values::EDisplay;

impl ComputedStyleBuilder {
    // core/css/resolver/style_adjuster.cc:489-525.
    pub fn AdjustStyleForMarker(&mut self, parent: &ComputedStyle) {
        if !parent.MarkerShouldBeInside() {
            // The outside offset depends on the marker's laid-out width.
            self.SetDisplay(EDisplay::kInlineBlock);
            self.SetWhiteSpace(EWhiteSpace::kPre);
            return;
        }
        let (start, end) = self.InlineMarginsForInside(parent);
        let mut margin = LogicalToPhysicalSetter::new(
            self.GetWritingDirection(),
            self,
            |b: &mut ComputedStyleBuilder, value: Length| b.SetMarginTop(&value),
            |b, value| b.SetMarginRight(&value),
            |b, value| b.SetMarginBottom(&value),
            |b, value| b.SetMarginLeft(&value),
        );
        margin.SetInlineStart(Length::Fixed(start.ToFloat()));
        margin.SetInlineEnd(Length::Fixed(end.ToFloat()));
    }

    // core/layout/list/list_marker.cc:25-34,363-389. Only style data is
    // needed here. The list object does not yet exist during style recalc.
    fn InlineMarginsForInside(&self, parent: &ComputedStyle) -> (LayoutUnit, LayoutUnit) {
        if !self.GetDisplayStyle().ContentBehavesAsNormal() {
            return Default::default();
        }
        if parent.GeneratesMarkerImage() {
            return (LayoutUnit::default(), LayoutUnit::from_signed(7));
        }
        let Some(kind) =
            (unsafe { parent.ListStyleType().Get().as_ref() }).filter(|kind| kind.IsCounterStyle())
        else {
            return Default::default();
        };
        let name = kind.GetCounterStyleName();
        if *name == *keywords::kDisclosureOpen || *name == *keywords::kDisclosureClosed {
            return (
                LayoutUnit::default(),
                LayoutUnit::from_f32(0.4 * self.GetFontDescription().SpecifiedSize()),
            );
        }
        if *name == *keywords::kDisc || *name == *keywords::kCircle || *name == *keywords::kSquare {
            return (
                LayoutUnit::from_signed(-1),
                LayoutUnit::from_f32(self.GetFontDescription().ComputedSize()),
            );
        }
        Default::default()
    }
}
