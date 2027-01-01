// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Frame and tree updates for IStyleEngine. Standalone callers that own
//! their DOM on the stack use the same implementation via StyleMutation.
#![allow(non_snake_case)]

use crate::media_queries::MediaValuesCachedData;
use layout_style::style::menu_list_inner_style::MenuListNativeThemeMetrics;

use dom::UserInteractionState;

/// The process-wide default sheets and newly parsed document sheets enter
/// through the same style inputs as sheets supplied by an embedder.
pub use crate::{InitializeUserAgentStyleSheets, ParseCSSIn, ParseCSSWithBaseIn};

pub enum StyleMutation<'a> {
    /// Edit a declaration block by inspector source range. Return the rule's
    /// coordinates so the inspector can query the refreshed sheet afterwards.
    #[cfg(feature = "inspector")]
    InspectorDeclarations {
        sheet_id: u64,
        range: [u32; 4],
        text: &'a str,
        result: &'a mut Result<(usize, usize), &'static str>,
    },
    /// Complete initial attachment of an injected engine using the Page's FontCache.
    AttachFontEngine(font_engine::FontEngineHandle),
    /// The media environment (viewport, DPR, preferred/forced color scheme,
    /// pointer/hover, ...) the Page computed for this Document.
    /// cpp: style_engine.cc:636-646 StyleEngine::MediaQueryAffectingValueChanged;
    /// document.cc:1204-1211 Document::MediaQueryAffectingValueChanged. The new values
    /// are compared against the RuleSets' media results at the next Update
    /// (StyleEngine::UpdateActiveStyle / MediaQueryEvaluator::DidResultsChange).
    MediaChanged(MediaValuesCachedData),
    /// The web theme's menu-list metrics. cpp: layout_theme_default.cc:91-121
    /// LayoutThemeDefault::ClampedMenuListArrowPaddingSize; a theme change
    /// reaches style through StyleEngine::PlatformColorsChanged
    /// (style_engine.cc:1388-1402), which recalcs every element.
    ThemeChanged(MenuListNativeThemeMetrics),
    /// Focus, hover, active and focus-visible elements. cpp: document.cc
    /// Document::SetHoverElement / SetActiveElement / SetFocusedElement
    /// (5775-5777, 5779-5786, 5896-6120) -> element.cc:6981-7000
    /// Element::PseudoStateChanged -> style_engine.cc:1982-2021
    /// StyleEngine::PseudoStateChangedForElement.
    InteractionStateChanged(UserInteractionState),
    /// Frame focus and page activity read by :focus and :window-inactive.
    /// cpp: frame_selection.cc:1206-1231 FrameSelection::FocusedOrActiveStateChanged ->
    /// StyleEngine::PseudoStateChangedForElement(kPseudoFocus...);
    /// focus_controller.cc:2447-2454 FocusController::SetActive.
    PageFocusChanged {
        focused_and_active: bool,
        page_active: bool,
    },
    /// The completed layout's container sizes (element, width, height).
    /// cpp: container_query_evaluator.cc:369-384 ContainerQueryEvaluator::SizeContainerChanged,
    /// called from LayoutBox::UpdateContainerQueryContainerSize via
    /// StyleEngine::UpdateStyleAndLayoutTreeForContainer.
    ContainerSizesChanged(&'a [(dom::Element, f64, f64)]),
    /// The same container sizes, keyed by the node ids Layout's size
    /// snapshot carries (`(node_id, width, height)`), so the caller needs no
    /// id -> Element map: it passes Layout's snapshot as an iterator.
    /// cpp: container_query_evaluator.cc ContainerQueryEvaluator::SizeContainerChanged,
    /// called per container from LayoutBox::UpdateContainerQueryContainerSize
    /// through StyleEngine::UpdateStyleAndLayoutTreeForContainer.
    ContainerSizesChangedForNodes(&'a mut dyn Iterator<Item = (u64, f64, f64)>),
    /// The Page's settings and the frame's view facts MediaValues reads
    /// (FrameMediaFacts). StyleEngine computes its MediaValuesCachedData from
    /// them (media_values_cached.cc MediaValuesCached::MediaValuesCachedData
    /// (Document&) -> MediaValues::Calculate*) and handles it as
    /// `MediaChanged`, and the LayoutTheme menu-list metrics as
    /// `ThemeChanged`. cpp: Document::MediaQueryAffectingValueChanged,
    /// called by LocalFrameView::SetLayoutSizeInternal, Page::SetDeviceScaleFactor,
    /// Page::SettingsChanged (preferred color scheme, forced colors).
    FrameMediaChanged(&'a crate::media_queries::FrameMediaFacts),
    /// Completed font loads changed the fonts a style may have read (a
    /// consumed `ch`/`ex`/`cap`/`ic` metric or a measured width). cpp:
    /// style_engine.cc:1373-1386 StyleEngine::FontsNeedUpdate, called by
    /// CSSFontSelector::FontsNeedUpdate: the MatchedPropertiesCache is
    /// invalidated (its entries hold the values computed from the previous
    /// fonts) and the font-metric dependent styles are marked for recalc
    /// (style_engine.cc:1342-1361 InvalidateStyleAndLayoutForFontUpdates).
    FontsNeedUpdate,
    /// The Document is going away. cpp: style_engine.cc:1041-1081
    /// StyleEngine::DidDetach / ClearResolvers.
    Detach,
}

use crate::DocumentStyleError;
use cssom::editing_style::{EditingStyleError, ReplacementStyleOperation, ReplacementStyleResult, SerializationStyleOperation};
use foundation::{Persistent, scrollbar_part::{ScrollbarPart, ScrollbarPartStyleState}};
use layout_style::style::{computed_style::ComputedStyle, page_style::IPageStyleResolver};
use std::{cell::RefCell, rc::Rc};

pub type ResolvedStyle = Result<Option<Persistent<ComputedStyle>>, DocumentStyleError>;
#[cfg(feature = "inspector")]
pub type InspectorRules = Vec<(String, Vec<cssom::CSSDeclaration>, Option<(u64, [u32; 4], String)>)>;

/// Document inputs and synchronous requests that can populate style caches.
/// The live arena already contains the dirty roots. Attach lends its identity,
/// and every subsequent update borrows that same document only for the call.
pub enum StyleTreeUpdate<'a> {
    Attach(&'a Rc<RefCell<dom::DOM>>),
    Detach,
    InteractionStateChanged(UserInteractionState),
    ContainerSizesChangedForNodes(&'a mut dyn Iterator<Item = (u64, f64, f64)>),
    EnsureElement {
        element: dom::Element,
        result: &'a mut Result<(), DocumentStyleError>,
    },
    FirstLine {
        document: &'a dom::Document,
        request: crate::FirstLineStyleRequest<'a>,
        result: &'a mut ResolvedStyle,
    },
    Scrollbar {
        node: u64,
        part: Option<(ScrollbarPart, ScrollbarPartStyleState)>,
        result: &'a mut ResolvedStyle,
    },
    Serialization {
        document: &'a dom::Document,
        operation: SerializationStyleOperation,
        result: &'a mut Option<Result<cssom::CSSInlineStyle, EditingStyleError>>,
    },
    Replacement {
        document: &'a dom::Document,
        operation: ReplacementStyleOperation,
        result: &'a mut Option<Result<ReplacementStyleResult, EditingStyleError>>,
    },
    #[cfg(feature = "inspector")]
    InspectorDeclarations {
        sheet_id: u64,
        range: [u32; 4],
        text: &'a str,
        result: &'a mut Result<(usize, usize), &'static str>,
    },
    #[cfg(feature = "inspector")]
    InspectorRules {
        document: &'a dom::Document,
        index: usize,
        result: &'a mut Result<InspectorRules, DocumentStyleError>,
    },
}

/// Facts provided by the frame. Only a print pass borrows the resolver
/// across layout, and the output slot itself is borrowed only for the call.
pub enum StyleFrameUpdate<'a, 'out> {
    AttachFontEngine(font_engine::FontEngineHandle),
    FrameMediaChanged(&'a crate::media_queries::FrameMediaFacts),
    PageFocusChanged { focused_and_active: bool, page_active: bool },
    FontsNeedUpdate,
    PrintPageStyles {
        document: &'a dom::Document,
        result: &'out mut Option<Box<dyn IPageStyleResolver + 'a>>,
    },
}

/// ComputedStyle is published synchronously on each element (element.cc,
/// Element::RecalcOwnStyle). Document owns the changed node sets until
/// layout consumes them. Only the summary and work for other engines move.
#[derive(Default)]
pub struct StyleChangeSet {
    pub impact: crate::StyleUpdateResult,
    pub animation: animation::CSSAnimationUpdate,
    pub font_pending: bool,
    pub font_metrics_pending: bool,
}

impl StyleChangeSet {
    /// A font retry can update only a subset of the previous pass. Keep the
    /// last animation and transition entry per node, just as CSSAnimations
    /// does before handing off its pending maps. The normal pass just moves.
    pub fn Merge(&mut self, next: Self) {
        self.impact.Merge(next.impact);
        self.font_pending = next.font_pending;
        self.font_metrics_pending = next.font_metrics_pending;
        if self.animation.IsEmpty() {
            self.animation = next.animation;
        } else if !next.animation.IsEmpty() {
            fn merge<T>(old: &mut Vec<T>, new: Vec<T>, id: impl Fn(&T) -> u64) {
                if new.is_empty() { return; }
                let changed: std::collections::HashSet<_> = new.iter().map(&id).collect();
                old.retain(|entry| !changed.contains(&id(entry)));
                old.extend(new);
            }
            merge(&mut self.animation.elements, next.animation.elements, |e| e.node_id);
            merge(&mut self.animation.transitions, next.animation.transitions, |t| t.node_id);
        }
    }
}
