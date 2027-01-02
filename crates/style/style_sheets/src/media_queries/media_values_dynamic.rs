// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Document- and container-backed MediaValues (media_values_dynamic.cc,
//! css_container_values.cc) and the container state snapshot they read.
//! Snapshots are published by the layout/scroll/anchor owner, never inferred
//! from viewport. Container-query evaluation over these values
//! (ContainerQueryEvaluator) stays with the resolver side in the facade.
use super::{
    color_space_gamut::ColorSpaceGamut,
    device_posture_provider::DevicePostureType,
    display_mode::DisplayMode,
    forced_colors::ForcedColors,
    navigation_controls::NavigationControls,
    preferred_color_scheme::PreferredColorScheme,
    preferred_contrast::PreferredContrast,
    scripting::Scripting,
    web_preferences::{HoverType, OutputDeviceUpdateAbilityType, PointerType},
    window_show_state::WindowShowState,
};
use super::{
    container_state::*, media_values::MediaValues, MediaValuesCached, MediaValuesCachedData,
};
use crate::css_primitive_value::UnitType;
use foundation::{AtomicString, IsHorizontalWritingMode, String, WritingDirectionMode, WritingMode};
use layout_style::style::{
    computed_style::ComputedStyle, computed_style_constants::TryTactic,
    position_area::PositionArea,
};

#[derive(Clone, PartialEq)]
pub struct ContainerFallback {
    pub name: Option<AtomicString>,
    pub tactics: [TryTactic; 3],
    pub area: PositionArea,
}
impl ContainerFallback {
    pub fn None() -> Self {
        Self {
            name: None,
            tactics: [TryTactic::kNone; 3],
            area: PositionArea::default(),
        }
    }
}
/// The owner supplies all state together. Missing snapshot means unavailable
/// layout state, which the condition visitor reports as Unknown.
#[derive(Clone, PartialEq)]
pub struct ContainerState {
    pub width: Option<f64>,
    pub scroll_state_available: bool,
    pub anchored_state_available: bool,
    pub height: Option<f64>,
    pub stuck_horizontal: ContainerStuckPhysical,
    pub stuck_vertical: ContainerStuckPhysical,
    pub stuck_inline: ContainerStuckLogical,
    pub stuck_block: ContainerStuckLogical,
    pub snapped: ContainerSnappedFlags,
    pub snapped_state_available: bool,
    pub scrollable_horizontal: ContainerScrollableFlags,
    pub scrollable_vertical: ContainerScrollableFlags,
    pub scrollable_inline: ContainerScrollableFlags,
    pub scrollable_block: ContainerScrollableFlags,
    pub scrolled_horizontal: ContainerScrolled,
    pub scrolled_vertical: ContainerScrolled,
    pub scrolled_inline: ContainerScrolled,
    pub scrolled_block: ContainerScrolled,
    pub anchored_fallback: ContainerFallback,
    pub abs_container_direction: WritingDirectionMode,
}
impl ContainerState {
    /// Publishing size does not synthesize scroll or anchor observations.
    pub fn SizeOnly(width: f64, height: f64, direction: WritingDirectionMode) -> Self {
        Self {
            width: Some(width),
            height: Some(height),
            scroll_state_available: false,
            anchored_state_available: false,
            stuck_horizontal: ContainerStuckPhysical::kNo,
            stuck_vertical: ContainerStuckPhysical::kNo,
            stuck_inline: ContainerStuckLogical::kNo,
            stuck_block: ContainerStuckLogical::kNo,
            snapped: 0,
            snapped_state_available: false,
            scrollable_horizontal: 0,
            scrollable_vertical: 0,
            scrollable_inline: 0,
            scrollable_block: 0,
            scrolled_horizontal: ContainerScrolled::kNone,
            scrolled_vertical: ContainerScrolled::kNone,
            scrolled_inline: ContainerScrolled::kNone,
            scrolled_block: ContainerScrolled::kNone,
            anchored_fallback: ContainerFallback::None(),
            abs_container_direction: direction,
        }
    }
}

pub struct DocumentMediaValues<'a> {
    document: &'a dom::style_document::StyleDocument,
    cached: MediaValuesCached,
    container: Option<usize>,
    style: Option<&'a ComputedStyle>,
    root_style: Option<&'a ComputedStyle>,
    state: Option<&'a ContainerState>,
}
impl<'a> DocumentMediaValues<'a> {
    pub fn new(document: &'a dom::style_document::StyleDocument, media: &MediaValuesCachedData) -> Self {
        Self {
            document,
            cached: MediaValuesCached::new(media),
            container: None,
            style: None,
            root_style: None,
            state: None,
        }
    }
    pub fn ForContainer(
        document: &'a dom::style_document::StyleDocument,
        index: usize,
        media: &MediaValuesCachedData,
        style: &'a ComputedStyle,
        state: Option<&'a ContainerState>,
    ) -> Self {
        let mut media = media.clone();
        media.em_size = style.GetFontDescription().SpecifiedSize();
        Self {
            document,
            cached: MediaValuesCached::new(&media),
            container: Some(index),
            style: Some(style),
            root_style: Some(style),
            state,
        }
    }
    pub fn WithRootStyle(mut self, root_style: &'a ComputedStyle) -> Self {
        self.root_style = Some(root_style);
        self
    }
    pub fn ContainerElement(&self) -> Option<usize> {
        self.container
    }
    /// The container's computed style, read by ContainerQueryEvaluator's
    /// anchored() fallback mapping.
    pub fn ContainerStyle(&self) -> Option<&'a ComputedStyle> {
        self.style
    }
    /// The container snapshot published by layout; None while unavailable.
    pub fn ContainerStateSnapshot(&self) -> Option<&'a ContainerState> {
        self.state
    }
}
// cpp: media_values_dynamic.cc / css_container_values.cc. The live document
// owner (and, for containers, the container's style and state) supplies
// these reads; device values come from the frame's MediaValuesCachedData.
impl MediaValues for DocumentMediaValues<'_> {
    fn DeviceWidth(&self) -> i32 {
        self.cached.DeviceWidth()
    }
    fn DeviceHeight(&self) -> i32 {
        self.cached.DeviceHeight()
    }
    fn DevicePixelRatio(&self) -> f32 {
        self.cached.DevicePixelRatio()
    }
    fn DeviceSupportsHDR(&self) -> bool {
        self.cached.DeviceSupportsHDR()
    }
    fn ColorBitsPerComponent(&self) -> i32 {
        self.cached.ColorBitsPerComponent()
    }
    fn MonochromeBitsPerComponent(&self) -> i32 {
        self.cached.MonochromeBitsPerComponent()
    }
    fn InvertedColors(&self) -> bool {
        self.cached.InvertedColors()
    }
    fn PrimaryPointerType(&self) -> PointerType {
        self.cached.PrimaryPointerType()
    }
    fn AvailablePointerTypes(&self) -> i32 {
        self.cached.AvailablePointerTypes()
    }
    fn PrimaryHoverType(&self) -> HoverType {
        self.cached.PrimaryHoverType()
    }
    fn OutputDeviceUpdateAbilityType(&self) -> OutputDeviceUpdateAbilityType {
        self.cached.OutputDeviceUpdateAbilityType()
    }
    fn AvailableHoverTypes(&self) -> i32 {
        self.cached.AvailableHoverTypes()
    }
    fn ThreeDEnabled(&self) -> bool {
        self.cached.ThreeDEnabled()
    }
    fn MediaType(&self) -> String {
        self.cached.MediaType()
    }
    fn DisplayMode(&self) -> DisplayMode {
        self.cached.DisplayMode()
    }
    fn WindowShowState(&self) -> WindowShowState {
        self.cached.WindowShowState()
    }
    fn Resizable(&self) -> bool {
        self.cached.Resizable()
    }
    fn StrictMode(&self) -> bool {
        self.cached.StrictMode()
    }
    fn HasValues(&self) -> bool {
        self.cached.HasValues()
    }
    fn ColorGamut(&self) -> ColorSpaceGamut {
        self.cached.ColorGamut()
    }
    fn GetPreferredColorScheme(&self) -> PreferredColorScheme {
        self.cached.GetPreferredColorScheme()
    }
    fn GetPreferredContrast(&self) -> PreferredContrast {
        self.cached.GetPreferredContrast()
    }
    fn PrefersReducedMotion(&self) -> bool {
        self.cached.PrefersReducedMotion()
    }
    fn PrefersReducedData(&self) -> bool {
        self.cached.PrefersReducedData()
    }
    fn PrefersReducedTransparency(&self) -> bool {
        self.cached.PrefersReducedTransparency()
    }
    fn GetForcedColors(&self) -> ForcedColors {
        self.cached.GetForcedColors()
    }
    fn GetNavigationControls(&self) -> NavigationControls {
        self.cached.GetNavigationControls()
    }
    fn GetHorizontalViewportSegments(&self) -> i32 {
        self.cached.GetHorizontalViewportSegments()
    }
    fn GetVerticalViewportSegments(&self) -> i32 {
        self.cached.GetVerticalViewportSegments()
    }
    fn GetDevicePosture(&self) -> DevicePostureType {
        self.cached.GetDevicePosture()
    }
    fn GetScripting(&self) -> Scripting {
        self.cached.GetScripting()
    }
    fn ViewportWidth(&self) -> f64 {
        self.cached.ViewportWidth()
    }
    fn ViewportHeight(&self) -> f64 {
        self.cached.ViewportHeight()
    }
    fn GetDocument(&self) -> Option<&dom::style_document::StyleDocument> {
        Some(self.document)
    }
    fn HasScrollState(&self) -> bool {
        self.state.is_some_and(|state| state.scroll_state_available)
    }
    fn HasAnchoredState(&self) -> bool {
        self.state
            .is_some_and(|state| state.anchored_state_available)
    }
    fn GetWritingMode(&self) -> WritingMode {
        self.style.map_or_else(
            || self.cached.GetWritingMode(),
            |s| s.GetWritingDirection().GetWritingMode(),
        )
    }
    fn Width(&self) -> Option<f64> {
        if self.container.is_some() {
            self.state.and_then(|s| s.width)
        } else {
            Some(self.cached.ViewportWidth())
        }
    }
    fn Height(&self) -> Option<f64> {
        if self.container.is_some() {
            self.state.and_then(|s| s.height)
        } else {
            Some(self.cached.ViewportHeight())
        }
    }
    fn ComputeLength(&self, value: f64, unit: UnitType) -> f64 {
        use UnitType::*;
        let fallback = || self.cached.ComputeLength(value, unit);
        if let Some(style) = self.style {
            let root = self.root_style.unwrap_or(style);
            let font_style = if matches!(unit, kRems | kRexs | kRchs | kRics | kRcaps | kRlhs) {
                root
            } else {
                style
            };
            let font = unsafe { &*font_style.GetFont() };
            let em = font_style.GetFontDescription().SpecifiedSize() as f64;
            let zoom = font_style.EffectiveZoom() as f64;
            let factor = match unit {
                kEms | kRems | kQuirkyEms => Some(em),
                kExs | kRexs => Some(
                    unsafe { font.PrimaryFont().as_ref() }
                        .filter(|d| d.GetFontMetrics().HasXHeight())
                        .map_or(em / 2.0, |d| d.GetFontMetrics().XHeight() as f64 / zoom),
                ),
                kChs | kRchs => Some(
                    unsafe { font.PrimaryFontWithDigitZero().as_ref() }
                        .map_or(0.0, |d| d.GetFontMetrics().ZeroWidth() as f64 / zoom),
                ),
                kIcs | kRics => Some(
                    unsafe { font.PrimaryFontWithCjkWater().as_ref() }
                        .and_then(|d| *d.IdeographicInlineSize())
                        .map_or(em, |v| v as f64 / zoom),
                ),
                kCaps | kRcaps => Some(
                    unsafe { font.PrimaryFont().as_ref() }
                        .map_or(0.0, |d| d.GetFontMetrics().CapHeight() as f64 / zoom),
                ),
                kLhs | kRlhs => Some(font_style.ComputedLineHeight() as f64 / zoom),
                _ => None,
            };
            if let Some(factor) = factor {
                return value * factor;
            }
        }
        let width = self.Width();
        let height = self.Height();
        let horizontal = IsHorizontalWritingMode(self.GetWritingMode());
        let inline = if horizontal { width } else { height };
        let block = if horizontal { height } else { width };
        let axis = match unit {
            kContainerWidth => width,
            kContainerHeight => height,
            kContainerInlineSize => inline,
            kContainerBlockSize => block,
            kContainerMin => inline.zip(block).map(|(a, b)| a.min(b)),
            kContainerMax => inline.zip(block).map(|(a, b)| a.max(b)),
            _ => return fallback(),
        };
        axis.map_or_else(fallback, |size| value * size / 100.0)
    }
    fn StuckHorizontal(&self) -> ContainerStuckPhysical {
        self.state
            .expect("container state must be available before evaluation")
            .stuck_horizontal
    }
    fn StuckVertical(&self) -> ContainerStuckPhysical {
        self.state
            .expect("container state must be available before evaluation")
            .stuck_vertical
    }
    fn StuckInline(&self) -> ContainerStuckLogical {
        self.state
            .expect("container state must be available before evaluation")
            .stuck_inline
    }
    fn StuckBlock(&self) -> ContainerStuckLogical {
        self.state
            .expect("container state must be available before evaluation")
            .stuck_block
    }
    fn SnappedFlags(&self) -> ContainerSnappedFlags {
        self.state
            .expect("container state must be available before evaluation")
            .snapped
    }
    fn ScrollableHorizontal(&self) -> ContainerScrollableFlags {
        self.state
            .expect("container state must be available before evaluation")
            .scrollable_horizontal
    }
    fn ScrollableVertical(&self) -> ContainerScrollableFlags {
        self.state
            .expect("container state must be available before evaluation")
            .scrollable_vertical
    }
    fn ScrollableInline(&self) -> ContainerScrollableFlags {
        self.state
            .expect("container state must be available before evaluation")
            .scrollable_inline
    }
    fn ScrollableBlock(&self) -> ContainerScrollableFlags {
        self.state
            .expect("container state must be available before evaluation")
            .scrollable_block
    }
    fn ScrolledHorizontal(&self) -> ContainerScrolled {
        self.state
            .expect("container state must be available before evaluation")
            .scrolled_horizontal
    }
    fn ScrolledVertical(&self) -> ContainerScrolled {
        self.state
            .expect("container state must be available before evaluation")
            .scrolled_vertical
    }
    fn ScrolledInline(&self) -> ContainerScrolled {
        self.state
            .expect("container state must be available before evaluation")
            .scrolled_inline
    }
    fn ScrolledBlock(&self) -> ContainerScrolled {
        self.state
            .expect("container state must be available before evaluation")
            .scrolled_block
    }
}
