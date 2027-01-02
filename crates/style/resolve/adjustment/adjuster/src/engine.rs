/*
 * Copyright (C) 1999 Lars Knoll (knoll@kde.org)
 * Copyright (C) 2003, 2004, 2005, 2006, 2007, 2008, 2009, 2010, 2011 Apple Inc.
 * All rights reserved.
 *
 * This library is free software; you can redistribute it and/or
 * modify it under the terms of the GNU Library General Public
 * License as published by the Free Software Foundation; either
 * version 2 of the License, or (at your option) any later version.
 *
 * This library is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the GNU
 * Library General Public License for more details.
 *
 * You should have received a copy of the GNU Library General Public License
 * along with this library; see the file COPYING.LIB.  If not, write to
 * the Free Software Foundation, Inc., 51 Franklin Street, Fifth Floor,
 * Boston, MA 02110-1301, USA.
 *
 */

//! StyleAdjuster::AdjustComputedStyle and RunUncacheableStyleAdjustment.
//! cpp: third_party/blink/renderer/core/css/resolver/style_adjuster.cc:1135-1458.
//! The resolver selects the parents and orders both passes around the cache.
use style_contracts::style_document::{StyleNodeState, StyleRelation};
use super::appearance::{
    ControlAppearanceContext, ControlAppearanceEngine, IControlAppearanceEngine,
};
use super::ElementType;
use style_contracts::values::DOMNamespace;
use foundation::DisplayAdjustmentContext;
use layout_style::style::appearance::AppearanceValue;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};
use layout_style::style::computed_style_constants::{IsHighlightPseudoElement, PseudoId};
use layout_style::style::display_adjustment::AdjustComputedDisplayForLayout;
use style_computed::layout_theme::SystemColorContext;
use style_model::media_values_cached_data::MediaValuesCachedData;
use style_values::EDisplay;

/// The first pass may be included in the cached result. The second always
/// uses the current element or its concrete pseudo, including on a cache hit.
// Kept: Blink StyleAdjuster embedder service, default impl in adjuster.
pub trait IStyleAdjusterEngine {
    fn AdjustComputedStyle(
        &self,
        context: &mut StyleAdjustmentContext<'_>,
    ) -> Result<(), &'static str>;
    fn RunUncacheableStyleAdjustment(
        &self,
        context: &mut UncacheableStyleContext<'_>,
    ) -> Result<(), &'static str>;
    fn DidDetach(&self, _document: style_contracts::Node) {}
}

/// Pseudo requests have no element in the computed adjustment pass.
/// The inheritance and layout parents may differ, e.g. for display:contents.
pub struct StyleAdjustmentContext<'a> {
    pub document: &'a style_contracts::style_document::StyleDocument,
    element: Option<usize>,
    pub pseudo_id: PseudoId,
    pub is_document_element: bool,
    pub parent: &'a ComputedStyle,
    pub layout_parent: &'a ComputedStyle,
    pub media: &'a MediaValuesCachedData,
    pub system_colors: SystemColorContext,
    pub builder: &'a mut ComputedStyleBuilder,
}

impl<'a> StyleAdjustmentContext<'a> {
    pub fn new(
        document: &'a style_contracts::style_document::StyleDocument,
        element: Option<usize>,
        pseudo_id: PseudoId,
        is_document_element: bool,
        parent: &'a ComputedStyle,
        layout_parent: &'a ComputedStyle,
        media: &'a MediaValuesCachedData,
        system_colors: SystemColorContext,
        builder: &'a mut ComputedStyleBuilder,
    ) -> Self {
        Self {
            document,
            element,
            pseudo_id,
            is_document_element,
            parent,
            layout_parent,
            media,
            system_colors,
            builder,
        }
    }

    pub fn GetElement(&self) -> Option<style_contracts::Element> {
        self.document.ElementHandle(self.element?)
    }
}

/// The theme needs a concrete element. Generated styles can lack one.
pub struct UncacheableStyleContext<'a> {
    pub document: &'a style_contracts::style_document::StyleDocument,
    element: Option<usize>,
    pub pseudo_id: PseudoId,
    pub inner_spin_button_width_dip: i32,
    pub builder: &'a mut ComputedStyleBuilder,
}

impl<'a> UncacheableStyleContext<'a> {
    pub fn new(
        document: &'a style_contracts::style_document::StyleDocument,
        element: Option<usize>,
        pseudo_id: PseudoId,
        inner_spin_button_width_dip: i32,
        builder: &'a mut ComputedStyleBuilder,
    ) -> Self {
        Self {
            document,
            element,
            pseudo_id,
            inner_spin_button_width_dip,
            builder,
        }
    }

    pub fn ElementOrPseudoElement(&self) -> Option<style_contracts::Element> {
        self.document.ElementHandle(self.element?)
    }
}

pub struct StyleAdjusterEngine {
    appearance: Box<dyn IControlAppearanceEngine>,
}

impl StyleAdjusterEngine {
    pub fn new(appearance: Box<dyn IControlAppearanceEngine>) -> Self {
        Self { appearance }
    }
}

impl Default for StyleAdjusterEngine {
    fn default() -> Self {
        Self::new(Box::new(ControlAppearanceEngine))
    }
}

impl IStyleAdjusterEngine for StyleAdjusterEngine {
    fn AdjustComputedStyle(
        &self,
        context: &mut StyleAdjustmentContext<'_>,
    ) -> Result<(), &'static str> {
        let builder = &mut *context.builder;
        let document = context.document;
        let element_if_not_pseudo = context.element;
        // style_adjuster.cc:1143-1148: an HTML element that is displayed (or
        // needs a layout object) gets its element-type adjustment first.
        // Element::LayoutObjectIsNeeded is false for display:none.
        let view = element_if_not_pseudo.map(|element| document.Query(element));
        if let Some(view) = view {
            if builder.Display() != EDisplay::kNone
                && view.node.IsElement("textarea", DOMNamespace::kHTML)
            {
                super::AdjustStyleForHTMLElement(builder, ElementType::kHTMLTextAreaElement);
            }
        }
        // style_adjuster.cc:1213-1216: a ::scroll-marker's layout parent is
        // its ::scroll-marker-group, not its originating element; its display
        // is adjusted against the group at attachment
        // (ScrollMarkerPseudoElement::AdjustedLayoutStyle).
        if builder.StyleType() != PseudoId::kPseudoIdScrollMarker {
            AdjustComputedDisplayForLayout(
                builder,
                context.layout_parent,
                &DisplayAdjustmentContext {
                    is_root: context.is_document_element,
                    ..Default::default()
                },
            );
        }
        // style_adjuster.cc:1218-1230: a scroll marker group always needs
        // layout containment, since it modifies its layout box structure
        // during layout; an in-flow one also needs size containment.
        if builder.StyleType() == PseudoId::kPseudoIdScrollMarkerGroup {
            use layout_style::style::computed_style_constants::Containment;
            let mut containment = builder.Contain() | Containment::kContainsLayout.value() as u32;
            if !builder.HasOutOfFlowPosition() {
                containment |= Containment::kContainsSize.value() as u32;
            }
            builder.SetContain(containment);
        }
        // style_adjuster.cc:1252,1261-1282: animated recascades start from an
        // adjusted base. Recompute forcing reasons instead of retaining a
        // former explicit z-index when the sampled value becomes auto.
        builder.SetForcesStackingContext(false);
        super::AdjustStyleForZIndex(builder, context.layout_parent);
        if context.is_document_element
            || matches!(
                builder.StyleType(),
                PseudoId::kPseudoIdBackdrop | PseudoId::kPseudoIdViewTransition
            )
            || element_if_not_pseudo.is_some_and(|element| {
                document.Query(element).Has(StyleNodeState::TopLayer)
                    || document
                        .Query(element).node
                        .IsElement("foreignObject", DOMNamespace::kSVG)
            })
        {
            builder.SetForcesStackingContext(true);
        }
        // style_adjuster.cc AdjustComputedStyle: resolve conflicting
        // overflow-x / overflow-y values right after the stacking context.
        if builder.OverflowX() != style_values::EOverflow::kVisible
            || builder.OverflowY() != style_values::EOverflow::kVisible
        {
            super::AdjustOverflow(builder);
        }
        // style_adjuster.cc:1291-1298: text decorations propagate to every
        // in-flow descendant through BaseTextDecorationData, which takes the
        // layout parent's applied decorations unless
        // StopPropagateTextDecorations (style_adjuster.cc:394-400) holds;
        // highlight pseudos propagate decorations with inheritance only.
        // InlinePaintContext and AppliedTextDecorations read this chain.
        let stop_propagation = builder.IsAtomicInlineDisplayType()
            || element_if_not_pseudo
                .is_some_and(|element| IsAtMediaUAShadowBoundary(document, element))
            || builder.IsFloating()
            || builder.HasOutOfFlowPosition()
            || element_if_not_pseudo.is_some_and(|element| {
                document.Query(element).node.IsElement("svg", DOMNamespace::kSVG)
                    && style_computed::element::IsOutermostSVG(document, element)
            })
            || builder.Display() == EDisplay::kRubyText;
        if stop_propagation || IsHighlightPseudoElement(context.pseudo_id) {
            builder.SetBaseTextDecorationData(foundation::Member::default());
        } else {
            builder.SetBaseTextDecorationData(foundation::Member::from_ptr(
                context.layout_parent.AppliedTextDecorationData(),
            ));
        }
        // style_adjuster.cc:1314-1321: finalize each image layer's shorter
        // longhand lists before forced colors and style publication.
        builder.AdjustBackgroundLayers();
        builder.AdjustMaskLayers();
        super::AdjustForForcedColorsMode(builder, context.media, context.system_colors)
            .map_err(|_| "forced-colors-system-color-owner")?;
        // StyleAdjuster::AdjustSliderContainerStyle (style_adjuster.cc:527-547,
        // 1323-1326). Resolve the perpendicular pan axis before effective touch action.
        if let Some(element) = element_if_not_pseudo.filter(|_| {
            view.is_some_and(|v| v.ShadowPseudoId() == Some("-webkit-slider-container"))
        }) {
            use foundation::{TextDirection, TouchAction, WritingMode};
            use layout_style::style::computed_style_constants::{ItemPosition, OverflowAlignment};
            use layout_style::style::style_self_alignment_data::StyleSelfAlignmentData;
            if !foundation::IsHorizontalWritingMode(builder.GetWritingMode()) {
                builder.SetTouchAction(TouchAction::kPanX);
            } else if foundation::RuntimeEnabledFeatures::NonStandardAppearanceValueSliderVerticalEnabled()
                && builder.Appearance() == AppearanceValue::kSliderVertical
            {
                builder.SetTouchAction(TouchAction::kPanX);
                builder.SetWritingMode(WritingMode::kVerticalRl);
                builder.SetDirection(TextDirection::kRtl);
            } else {
                builder.SetTouchAction(TouchAction::kPanY);
                builder.SetWritingMode(WritingMode::kHorizontalTb);
                if document.OwnerShadowHost(element)
                    .is_some_and(|host| document.Query(host).Has(StyleNodeState::HasDataList))
                {
                    builder.SetAlignSelf(&StyleSelfAlignmentData::new_nonlegacy(
                        ItemPosition::kCenter,
                        OverflowAlignment::kUnsafe,
                    ));
                }
            }
        }
        super::AdjustEffectiveTouchAction(builder, context.parent, document, element_if_not_pseudo);
        Ok(())
    }

    // cpp: style_adjuster.cc:1389-1458. Pseudos without a concrete
    // element have no theme owner. Controls use their retained DOM type.
    fn RunUncacheableStyleAdjustment(
        &self,
        context: &mut UncacheableStyleContext<'_>,
    ) -> Result<(), &'static str> {
        let builder = &mut *context.builder;
        let Some(element) = context
            .element
            .filter(|_| builder.Appearance() != AppearanceValue::kNone)
        else {
            builder.SetEffectiveAppearance(AppearanceValue::kNone);
            return Ok(());
        };
        self.appearance
            .AdjustStyle(&mut ControlAppearanceContext::new(
                context.document,
                element,
                builder,
                context.inner_spin_button_width_dip,
            ))
    }

    fn DidDetach(&self, document: style_contracts::Node) {
        self.appearance.DidDetach(document);
    }
}

// cpp: style_adjuster.cc:376-386. The element's parent must be a
// ShadowRoot whose host is an HTMLMediaElement.
fn IsAtMediaUAShadowBoundary(document: &style_contracts::style_document::StyleDocument, element: usize) -> bool {
    document
        .ContainingShadowRoot(element)
        .filter(|&root| document.Traverse(element, StyleRelation::Parent).First() == Some(root))
        .and_then(|root| document.Traverse(root, StyleRelation::ShadowHost).First())
        .is_some_and(|host| {
            let host = document.Query(host).node;
            host.IsHTMLElement("video") || host.IsHTMLElement("audio")
        })
}
