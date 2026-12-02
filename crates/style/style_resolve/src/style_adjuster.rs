/*
 * Copyright (C) 2013 Google, Inc.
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
 */
// cpp: third_party/blink/renderer/core/css/resolver/style_adjuster.h
// cpp: third_party/blink/renderer/core/css/resolver/style_adjuster.cc
// Source commit: 6c1d401fcca5e1b0030563a90c2f2bba168e0c15.
// The generic StyleAdjuster<B: StyleAdjusterBackend> (and its DOM backend
// trait) had no implementation and was removed. The production resolver
// (style::resolver::production_style_resolver) keeps the element-type cache
// key and calls the shared source branches below.

// cpp: style_adjuster.cc:402-408,1261-1268. Share this source branch with
// production publication instead of reconstructing stacking from paint's
// projected z-index. Call after display/position adjustment on the canonical
// builder. The resolver initializes non-inherited flags before this branch;
// other context-forcing reasons remain owned by the surrounding adjustment.
pub fn AdjustStyleForZIndex(builder: &mut ComputedStyleBuilder, layout_parent: &ComputedStyle) {
    if builder.GetPosition() != EPosition::kStatic
        || layout_parent.IsDisplayFlex()
        || layout_parent.IsDisplayWebkitBox()
        || layout_parent.IsDisplayGrid()
        || layout_parent.IsDisplayGridLanes()
    {
        builder.SetAllowsZIndex(true);
        if !builder.HasAutoZIndex() {
            builder.SetForcesStackingContext(true);
        }
    }
}

/// cpp: style_adjuster.cc:410-431. TextControlInnerEditorElement's custom
/// style calls the editing-only adjustment after installing its user-modify
/// value, independently of the resolver's full element adjustment.
pub fn AdjustStyleForEditingValues(builder: &mut ComputedStyleBuilder) {
    if builder.UserModify() != EUserModify::kReadWritePlaintextOnly {
        return;
    }
    match builder.WhiteSpace() {
        EWhiteSpace::kNormal | EWhiteSpace::kPreLine => {
            builder.SetWhiteSpace(EWhiteSpace::kPreWrap)
        }
        EWhiteSpace::kNowrap => builder.SetWhiteSpace(EWhiteSpace::kPre),
        _ => {}
    }
}

use foundation::{EPosition, EUserModify};
use layout_style::css::white_space::EWhiteSpace;
use layout_style::style::computed_style::{ComputedStyle, ComputedStyleBuilder};

/// The foreign DOM class discriminator consumed by this source pair. This
/// class-key enum introduces no Element or style object implementation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElementType {
    kHTMLImageElement,
    kHTMLTableElement,
    kHTMLFrameElement,
    kHTMLFrameSetElement,
    kHTMLFencedFrameElement,
    kHTMLLegendElement,
    kHTMLMarqueeElement,
    kHTMLTextAreaElement,
    kHTMLEmbedElement,
    kHTMLObjectElement,
    kHTMLBodyElement,
    kHTMLBRElement,
    kHTMLWBRElement,
    kHTMLMeterElement,
    kHTMLProgressElement,
    kHTMLCanvasElement,
    kHTMLAudioElement,
    kHTMLVideoElement,
    kHTMLInputElement,
    kHTMLSelectElement,
    kHTMLIFrameElement,
    kIsNotElement,
    kMathMLAnchorElement,
    kMathMLElement,
    kMathMLFractionElement,
    kMathMLOperatorElement,
    kMathMLPaddedElement,
    kMathMLRadicalElement,
    kMathMLRowElement,
    kMathMLScriptsElement,
    kMathMLSpaceElement,
    kMathMLTableCellElement,
    kMathMLTokenElement,
    kMathMLUnderOverElement,
    kSVGSVGElement,
    kSVGUseElement,
    kSVGGElement,
    kSVGTSpanElement,
    kSVGForeignObjectElement,
    kSVGTextElement,
    kSVGAElement,
    kSVGAnimateElement,
    kSVGAnimateMotionElement,
    kSVGAnimateTransformElement,
    kSVGCircleElement,
    kSVGClipPathElement,
    kSVGDefsElement,
    kSVGDescElement,
    kSVGEllipseElement,
    kSVGFEBlendElement,
    kSVGFEColorMatrixElement,
    kSVGFEComponentTransferElement,
    kSVGFECompositeElement,
    kSVGFEConvolveMatrixElement,
    kSVGFEDiffuseLightingElement,
    kSVGFEDisplacementMapElement,
    kSVGFEDistantLightElement,
    kSVGFEDropShadowElement,
    kSVGFEFloodElement,
    kSVGFEFuncAElement,
    kSVGFEFuncBElement,
    kSVGFEFuncGElement,
    kSVGFEFuncRElement,
    kSVGFEGaussianBlurElement,
    kSVGFEImageElement,
    kSVGFEMergeElement,
    kSVGFEMergeNodeElement,
    kSVGFEMorphologyElement,
    kSVGFEOffsetElement,
    kSVGFEPointLightElement,
    kSVGFESpecularLightingElement,
    kSVGFESpotLightElement,
    kSVGFETileElement,
    kSVGFETurbulenceElement,
    kSVGFilterElement,
    kSVGImageElement,
    kSVGLinearGradientElement,
    kSVGLineElement,
    kSVGMarkerElement,
    kSVGMaskElement,
    kSVGMetadataElement,
    kSVGMPathElement,
    kSVGPathElement,
    kSVGPatternElement,
    kSVGPolygonElement,
    kSVGPolylineElement,
    kSVGRadialGradientElement,
    kSVGRectElement,
    kSVGScriptElement,
    kSVGSetElement,
    kSVGStopElement,
    kSVGStyleElement,
    kSVGSwitchElement,
    kSVGSymbolElement,
    kSVGTextPathElement,
    kSVGTitleElement,
    kSVGUnknownElement,
    kSVGViewElement,
    kHTMLAnchorElement,
    kHTMLAreaElement,
    kHTMLBaseElement,
    kHTMLBDIElement,
    kHTMLButtonElement,
    kHTMLCredentialElement,
    kHTMLDataElement,
    kHTMLDataListElement,
    kHTMLDetailsElement,
    kHTMLDialogElement,
    kHTMLDirectoryElement,
    kHTMLDivElement,
    kHTMLDListElement,
    kHTMLElement,
    kHTMLFieldSetElement,
    kHTMLFontElement,
    kHTMLFormElement,
    kHTMLGeolocationElement,
    kHTMLHeadElement,
    kHTMLHeadingElement,
    kHTMLHRElement,
    kHTMLHtmlElement,
    kHTMLInstallElement,
    kHTMLLabelElement,
    kHTMLLIElement,
    kHTMLLinkElement,
    kHTMLLoginElement,
    kHTMLMapElement,
    kHTMLMenuBarElement,
    kHTMLMenuElement,
    kHTMLMenuItemElement,
    kHTMLMenuListElement,
    kHTMLMetaElement,
    kHTMLModElement,
    kHTMLNoEmbedElement,
    kHTMLNoScriptElement,
    kHTMLOListElement,
    kHTMLOptGroupElement,
    kHTMLOptionElement,
    kHTMLOutputElement,
    kHTMLParagraphElement,
    kHTMLParamElement,
    kHTMLPictureElement,
    kHTMLPreElement,
    kHTMLQuoteElement,
    kHTMLScriptElement,
    kHTMLSearchElement,
    kHTMLSelectedContentElement,
    kHTMLSlotElement,
    kHTMLSourceElement,
    kHTMLSpanElement,
    kHTMLStyleElement,
    kHTMLSubMenuElement,
    kHTMLSummaryElement,
    kHTMLTableCaptionElement,
    kHTMLTableCellElement,
    kHTMLTableColElement,
    kHTMLTableRowElement,
    kHTMLTableSectionElement,
    kHTMLTemplateElement,
    kHTMLTimeElement,
    kHTMLTitleElement,
    kHTMLTrackElement,
    kHTMLUListElement,
    kHTMLUnknownElement,
    kHTMLUserMediaElement,
    kHTMLCameraElement,
    kHTMLMicrophoneElement,
}

// cpp: style_adjuster.h:87-99
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ElementTypeForCache {
    pub element_type: ElementType,
}
impl ElementTypeForCache {
    pub fn CacheEntryIsStyleAdjusted(&self) -> bool {
        self.element_type != ElementType::kIsNotElement
    }
}

#[cfg(test)]
mod z_index_adjustment_tests {
    use super::*;
    use foundation::EDisplay;

    #[test]
    fn source_parent_predicates_include_inline_legacy_and_grid_lanes_displays() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        for display in [
            EDisplay::kFlex,
            EDisplay::kInlineFlex,
            EDisplay::kWebkitBox,
            EDisplay::kWebkitInlineBox,
            EDisplay::kGrid,
            EDisplay::kInlineGrid,
            EDisplay::kGridLanes,
            EDisplay::kInlineGridLanes,
        ] {
            let mut parent = ComputedStyleBuilder::from_style(initial);
            parent.SetDisplay(display);
            let parent = unsafe { &*parent.TakeStyle() };
            let mut child = ComputedStyleBuilder::from_style(initial);
            child.SetZIndex(3);
            AdjustStyleForZIndex(&mut child, parent);
            assert!(child.AllowsZIndex(), "{display:?}");
            assert!(child.ForcesStackingContext(), "{display:?}");
            let mut auto = ComputedStyleBuilder::from_style(initial);
            AdjustStyleForZIndex(&mut auto, parent);
            assert!(auto.AllowsZIndex());
            assert!(!auto.ForcesStackingContext());
        }
    }

    #[test]
    fn ordinary_static_box_does_not_gain_z_index_or_lose_other_context_reason() {
        let _heap = foundation::LayoutHeapScope::new();
        let initial = unsafe { &*ComputedStyle::GetInitialStyleSingleton() };
        let mut builder = ComputedStyleBuilder::from_style(initial);
        builder.SetZIndex(9);
        AdjustStyleForZIndex(&mut builder, initial);
        assert!(!builder.AllowsZIndex());
        assert!(!builder.ForcesStackingContext());
        builder.SetForcesStackingContext(true);
        AdjustStyleForZIndex(&mut builder, initial);
        assert!(!builder.AllowsZIndex());
        assert!(builder.ForcesStackingContext());
    }
}
