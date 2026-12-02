// Copyright 2014 The Chromium Authors
// Use of this source code is governed by a BSD-style license that can be
// found in the LICENSE file.
//
// cpp: third_party/blink/renderer/core/css/style_rule_keyframe.h (KeyframeOffset)
// cpp: third_party/blink/renderer/core/animation/timeline_offset.h (NamedRange)
// The StyleRuleKeyframe class itself lives with the stylesheet layer
// (style::style_rule_keyframe), next to the parser that builds it.

#![allow(non_snake_case, non_camel_case_types)]

#[repr(u8)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TimelineNamedRange {
    #[default]
    kNone,
    kCover,
    kContain,
    kEntry,
    kEntryCrossing,
    kExit,
    kExitCrossing,
    kScroll,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyframeOffset {
    pub name: TimelineNamedRange,
    pub percent: f64,
}
impl KeyframeOffset {
    pub fn new(name: TimelineNamedRange, percent: f64) -> Self {
        Self { name, percent }
    }
}
impl Default for KeyframeOffset {
    fn default() -> Self {
        Self::new(TimelineNamedRange::kNone, 0.0)
    }
}
