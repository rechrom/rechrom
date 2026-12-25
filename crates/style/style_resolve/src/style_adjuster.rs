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
// trait) had no implementation and was removed. StyleResolver
// (style_resolver.rs) keeps the element-type cache key and calls the shared
// source branches below.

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

// style_adjuster.cc:119-156,914-990,1000-1010,1030,1359-1360.
// The computed CSS value is local. The value used for hit testing intersects
// ancestor restrictions up to the user-scrollable boundary on each axis.
pub fn AdjustEffectiveTouchAction(
    builder: &mut ComputedStyleBuilder,
    parent: &ComputedStyle,
    document: &dom::Document,
    element: Option<usize>,
) {
    use foundation::TouchAction as Action;
    use dom::persistent_document::DOMNamespace;
    use style_values::EDisplay;
    let mut inherited = parent.EffectiveTouchAction();
    let Some(element) = element else {
        builder.SetEffectiveTouchAction(inherited);
        return;
    };
    let mut local = builder.GetTouchAction();
    if local == Action::kAuto && inherited == Action::kAuto {
        builder.SetEffectiveTouchAction(Action::kAuto);
        return;
    }
    let node = document.Node(element);
    if matches!(builder.Display(), EDisplay::kNone | EDisplay::kContents)
        || builder.IsDisplayTableRowOrColumnType()
        || (builder.IsNonAtomicInlineDisplayType()
            && !node.IsElement("img", DOMNamespace::kHTML)
            && !node.IsElement("svg", DOMNamespace::kSVG)
            && !(node.IsElement("canvas", DOMNamespace::kHTML) && document.ScriptingEnabled()))
    {
        local = Action::kAuto;
    }
    if local & Action::kPanX != Action::kNone {
        local |= Action::kInternalPanXScrolls;
    }
    if local & Action::kPan != Action::kNone {
        local |= Action::kInternalNotWritable;
    }
    if builder.ScrollsOverflow() {
        let propagates_to_viewport = node.IsElement("body", DOMNamespace::kHTML)
            && document.FirstBodyElement() == Some(element)
            && parent.IsOverflowVisibleAlongBothAxes()
            && parent.EffectiveContainment() == 0
            && builder.Contain() == 0;
        if !propagates_to_viewport {
            if ComputedStyle::ScrollsOverflowValue(builder.OverflowX()) {
                inherited |= Action::kPanX | Action::kInternalPanXScrolls;
            }
            if ComputedStyle::ScrollsOverflowValue(builder.OverflowY()) {
                inherited |= Action::kPanY;
            }
            inherited |= Action::kInternalNotWritable;
        }
    }
    builder.SetEffectiveTouchAction(local & inherited);
}

// cpp: style_adjuster.cc IsOverflowClipOrVisible (anonymous namespace).
fn IsOverflowClipOrVisible(overflow: style_values::EOverflow) -> bool {
    overflow == style_values::EOverflow::kClip || overflow == style_values::EOverflow::kVisible
}

/// cpp: style_adjuster.cc StyleAdjuster::AdjustOverflow, called from
/// AdjustComputedStyle when either axis is not `visible`. A scrolling value on
/// one axis turns `visible` on the other into `auto` and `clip` into `hidden`
/// (css-overflow-3: visible/clip only combine with visible/clip); tables keep
/// only hidden/visible, both axes alike; `overlay` is a legacy alias of auto.
/// SingleAxisScrollContainers is disabled at the pinned revision.
pub fn AdjustOverflow(builder: &mut ComputedStyleBuilder) {
    use style_values::EOverflow;
    debug_assert!(
        builder.OverflowX() != EOverflow::kVisible || builder.OverflowY() != EOverflow::kVisible
    );
    let overflow_is_clip_or_visible =
        IsOverflowClipOrVisible(builder.OverflowY()) && IsOverflowClipOrVisible(builder.OverflowX());
    if !overflow_is_clip_or_visible && builder.IsDisplayTable() {
        if builder.OverflowX() != EOverflow::kHidden {
            builder.SetOverflowX(EOverflow::kVisible);
        }
        if builder.OverflowY() != EOverflow::kHidden {
            builder.SetOverflowY(EOverflow::kVisible);
        }
        if builder.OverflowX() == EOverflow::kVisible {
            builder.SetOverflowY(EOverflow::kVisible);
        } else if builder.OverflowY() == EOverflow::kVisible {
            builder.SetOverflowX(EOverflow::kVisible);
        }
    } else if !IsOverflowClipOrVisible(builder.OverflowY()) {
        if builder.OverflowX() == EOverflow::kVisible {
            builder.SetOverflowX(EOverflow::kAuto);
        } else if builder.OverflowX() == EOverflow::kClip
            && !foundation::RuntimeEnabledFeatures::SingleAxisScrollContainersEnabled()
        {
            builder.SetOverflowX(EOverflow::kHidden);
        }
    } else if !IsOverflowClipOrVisible(builder.OverflowX()) {
        if builder.OverflowY() == EOverflow::kVisible {
            builder.SetOverflowY(EOverflow::kAuto);
        } else if builder.OverflowY() == EOverflow::kClip
            && !foundation::RuntimeEnabledFeatures::SingleAxisScrollContainersEnabled()
        {
            builder.SetOverflowY(EOverflow::kHidden);
        }
    }
    if builder.OverflowY() == EOverflow::kOverlay {
        builder.SetOverflowY(EOverflow::kAuto);
    }
    if builder.OverflowX() == EOverflow::kOverlay {
        builder.SetOverflowX(EOverflow::kAuto);
    }
}

/// cpp: style_adjuster.cc:548-679 StyleAdjuster::AdjustStyleForHTMLElement,
/// called from AdjustComputedStyle (style_adjuster.cc:1143-1148) for an HTML
/// element that is displayed or needs a layout object. The caller passes the
/// element's ElementType.
/// Only the kHTMLTextAreaElement case is translated; the other cases
/// (image collapse, table text-align, frame/frameset, fenced frame zoom,
/// legend blockification, marquee clip, plug-in compositing, secondary
/// body, br/wbr, meter/progress, ...) are not translated yet.
pub fn AdjustStyleForHTMLElement(builder: &mut ComputedStyleBuilder, element_type: ElementType) {
    use style_values::{EDisplay, EOverflow};
    match element_type {
        // cpp: style_adjuster.cc:608-622.
        ElementType::kHTMLTextAreaElement => {
            // Textarea considers overflow visible as auto.
            if builder.OverflowX() == EOverflow::kVisible {
                builder.SetOverflowX(EOverflow::kAuto);
            }
            if builder.OverflowY() == EOverflow::kVisible {
                builder.SetOverflowY(EOverflow::kAuto);
            }
            // See https://drafts.csswg.org/css-display/#unbox-html
            if builder.Display() == EDisplay::kContents {
                builder.SetDisplay(EDisplay::kNone);
            }
        }
        _ => {}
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

use style_values::{EPosition, EUserModify};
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
    use style_values::EDisplay;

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

// cpp: style_adjuster.cc:1043-1102 AdjustForForcedColorsMode, with the
// LayoutTheme system colors (layout_theme.rs) of the document.
use crate::layout_theme::{ResolveSystemColor, SystemColorContext};
use crate::media_queries::{MediaValuesCachedData, PreferredColorScheme};
use font_engine::description::FontVariantEmoji;
use foundation::{AtomicString, Member, Vector};
use style_values::{EForcedColorAdjust};
use layout_style::style::color_scheme::mojom::blink::ColorScheme;
use layout_style::style::computed_style_initial_values::ComputedStyleInitialValues;

pub fn AdjustForForcedColorsMode(
    builder: &mut ComputedStyleBuilder,
    media: &MediaValuesCachedData,
    system_colors: SystemColorContext,
) -> Result<(), ()> {
    if !builder.InForcedColorsMode() || builder.ForcedColorAdjust() != EForcedColorAdjust::kAuto {
        return Ok(());
    }

    builder.SetTextShadow(Member::from_ptr(
        ComputedStyleInitialValues::InitialTextShadow().unwrap_or(std::ptr::null_mut()),
    ));
    builder.SetBoxShadow(Member::from_ptr(
        ComputedStyleInitialValues::InitialBoxShadow().unwrap_or(std::ptr::null_mut()),
    ));
    let schemes: Vector<AtomicString> = vec![
        AtomicString::from_str("light"),
        AtomicString::from_str("dark"),
    ];
    builder.SetColorScheme(&schemes);
    builder.SetScrollbarColor(Member::from_ptr(
        ComputedStyleInitialValues::InitialScrollbarColor().unwrap_or(std::ptr::null_mut()),
    ));
    if builder.AccentColor().IsAutoColor()
        || builder.ShouldForceColor(builder.AccentColor().ToStyleColor())
    {
        builder.SetAccentColor(&ComputedStyleInitialValues::InitialAccentColor());
    }
    if !builder.HasUrlBackgroundImage() {
        builder.ClearBackgroundImage();
    }

    let scheme = if media.preferred_color_scheme == PreferredColorScheme::kDark {
        ColorScheme::kDark
    } else {
        ColorScheme::kLight
    };
    if builder.InternalForcedBackgroundColor().IsSystemColor() {
        let color = ResolveSystemColor(
            builder.InternalForcedBackgroundColor(),
            scheme,
            system_colors,
        )
        .ok_or(())?;
        builder.SetInternalForcedBackgroundColor(&color);
    }
    // EmojiMonochromeRendering is stable at the pinned Chromium revision.
    let variant = builder.GetFontDescription().VariantEmoji();
    if matches!(
        variant,
        FontVariantEmoji::kNormalVariantEmoji | FontVariantEmoji::kUnicodeVariantEmoji
    ) {
        let mut description = builder.GetFontDescription().clone();
        description.SetVariantEmoji(FontVariantEmoji::kTextVariantEmoji);
        crate::style_builder::StageFontDescription(builder, &description);
    }
    if builder.InternalForcedColor().IsSystemColor() {
        let color = ResolveSystemColor(builder.InternalForcedColor(), scheme, system_colors)
            .ok_or(())?;
        builder.SetInternalForcedColor(&color);
    }
    if builder.InternalForcedVisitedColor().IsSystemColor() {
        let color =
            ResolveSystemColor(builder.InternalForcedVisitedColor(), scheme, system_colors)
                .ok_or(())?;
        builder.SetInternalForcedVisitedColor(&color);
    }
    Ok(())
}
