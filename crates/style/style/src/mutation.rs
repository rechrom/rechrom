// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The Style engine's input door: every outside fact that reaches Blink's
//! StyleEngine from the Document, Page or frame arrives as one
//! `StyleMutation` through `StyleEngine::Apply`. The engine changes its own
//! state in place and reports only a `LifecycleInvalidation`.
#![allow(non_snake_case)]

use crate::media_queries::MediaValuesCachedData;
use crate::resolver::production_style_builder::FontMetricsResolver;
use layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics;
use std::rc::Rc;

use dom::UserInteractionState;

pub enum StyleMutation<'a> {
    /// The media environment (viewport, DPR, preferred/forced color scheme,
    /// pointer/hover, ...) the Page computed for this Document.
    /// cpp: style_engine.cc StyleEngine::MediaQueryAffectingValueChanged;
    /// document.cc Document::MediaQueryAffectingValueChanged. The new values
    /// are compared against the RuleSets' media results at the next Update
    /// (StyleEngine::UpdateActiveStyle / MediaQueryEvaluator::DidResultsChange).
    MediaChanged(MediaValuesCachedData),
    /// The font metrics owner used for font-relative units (ex, ch, ic, cap,
    /// rex, ...). cpp: CSSFontSelector / FontSizeFunctions reached through
    /// StyleResolverState::FontBuilder (font_builder.cc).
    FontMetricsChanged(Rc<dyn FontMetricsResolver>),
    /// The web theme's menu-list metrics. cpp: layout_theme_default.cc:91-121
    /// LayoutThemeDefault::ClampedMenuListArrowPaddingSize; a theme change
    /// reaches style through StyleEngine::PlatformColorsChanged
    /// (style_engine.cc), which recalcs every element.
    ThemeChanged(MenuListNativeThemeMetrics),
    /// Focus, hover, active and focus-visible elements. cpp: document.cc
    /// Document::SetHoverElement / SetActiveElement / SetFocusedElement ->
    /// Element::PseudoStateChanged -> StyleEngine::PseudoStateChangedForElement.
    InteractionStateChanged(UserInteractionState),
    /// Frame focus and page activity read by :focus and :window-inactive.
    /// cpp: frame_selection.cc FrameSelection::FocusedOrActiveStateChanged ->
    /// StyleEngine::PseudoStateChangedForElement(kPseudoFocus...);
    /// focus_controller.cc FocusController::SetActive.
    PageFocusChanged {
        focused_and_active: bool,
        page_active: bool,
    },
    /// The completed layout's container sizes (element, width, height).
    /// cpp: container_query_evaluator.cc ContainerQueryEvaluator::SizeContainerChanged,
    /// called from LayoutBox::UpdateContainerQueryContainerSize via
    /// StyleEngine::UpdateStyleAndLayoutTreeForContainer.
    ContainerSizesChanged(&'a [(dom::Element, f64, f64)]),
    /// The Document is going away. cpp: style_engine.cc:1041-1081
    /// StyleEngine::DidDetach / ClearResolvers.
    Detach,
}
