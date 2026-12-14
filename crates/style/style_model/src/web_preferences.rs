// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
#![allow(non_camel_case_types, non_upper_case_globals)]
// cpp: third_party/blink/public/mojom/webpreferences/web_preferences.mojom:15-20
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerType {
    kPointerNone = 1,
    kPointerCoarseType = 2,
    kPointerFineType = 4,
}
impl PointerType {
    pub const kPointerFirstType: Self = Self::kPointerNone;
}

// cpp: third_party/blink/public/mojom/webpreferences/web_preferences.mojom:22-26
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoverType {
    kHoverNone = 1,
    kHoverHoverType = 2,
}
impl HoverType {
    pub const kHoverFirstType: Self = Self::kHoverNone;
}

/// The pointer-device WebPreferences the browser computes from the host
/// (content/browser/web_contents/slow_web_preference_cache.cc:179-186:
/// ui::GetAvailablePointerAndHoverTypes, GetPrimaryPointerType,
/// GetPrimaryHoverType, MaxTouchPoints) and WebViewImpl::
/// ApplyWebPreferences copies into the Page's Settings
/// (primaryPointerType, availablePointerTypes, primaryHoverType,
/// availableHoverTypes, maxTouchPoints). MediaValues::
/// CalculatePrimaryPointerType and friends (media_values.cc:352-383) and
/// NavigatorEvents::maxTouchPoints (navigator_events.cc:40-42) read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointerDeviceSettings {
    pub primary_pointer_type: PointerType,
    /// Bit field of PointerType values.
    pub available_pointer_types: i32,
    pub primary_hover_type: HoverType,
    /// Bit field of HoverType values.
    pub available_hover_types: i32,
    /// WebPreferences::pointer_events_max_touch_points.
    pub max_touch_points: i32,
}

impl Default for PointerDeviceSettings {
    /// WebPreferences' initial values (web_preferences.cc): no pointer, no
    /// hover, no touch points, until the browser loads the host's.
    fn default() -> Self {
        Self {
            primary_pointer_type: PointerType::kPointerNone,
            available_pointer_types: PointerType::kPointerNone as i32,
            primary_hover_type: HoverType::kHoverNone,
            available_hover_types: HoverType::kHoverNone as i32,
            max_touch_points: 0,
        }
    }
}

impl PointerType {
    /// static_cast<blink::mojom::PointerType>(ui::PointerType)
    /// (slow_web_preference_cache.cc:181-182): one ui::PointerType value,
    /// whose numbering is Blink's (web_preferences.cc static_asserts).
    pub fn FromUiPointerType(value: i32) -> Self {
        match value {
            2 => Self::kPointerCoarseType,
            4 => Self::kPointerFineType,
            _ => Self::kPointerNone,
        }
    }
}

impl HoverType {
    /// static_cast<blink::mojom::HoverType>(ui::HoverType)
    /// (slow_web_preference_cache.cc:183-184).
    pub fn FromUiHoverType(value: i32) -> Self {
        match value {
            2 => Self::kHoverHoverType,
            _ => Self::kHoverNone,
        }
    }
}

// cpp: third_party/blink/public/mojom/webpreferences/web_preferences.mojom:33-36
#[repr(i32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OutputDeviceUpdateAbilityType {
    kSlowType,
    kFastType,
}
