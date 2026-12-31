// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! SVGImage::PaintRecordForCurrentFrame (svg_image.cc:457-498).
//! Compare the effects already sampled by the animation engine without
//! advancing the document clock or interpolating a second time.

use crate::CSSAnimationEngine;
use animation_data::{AnimationPropertyFlags, CSSAnimationKey};
use cssom::CSSDeclaration;

/// Values that reached the image document's animation cascade. A media
/// change can recreate effects with new IDs while producing the same values
/// for a given container. Keep list order, origin and target identity.
#[derive(Default, PartialEq)]
pub struct ImageAnimationSample {
    pub animations: Vec<(CSSAnimationKey, Vec<CSSDeclaration>)>,
    pub transitions: Vec<(u64, Vec<CSSDeclaration>)>,
    pub flags: Vec<AnimationPropertyFlags>,
}

impl CSSAnimationEngine {
    fn ImageSamples(&self) -> impl Iterator<Item = (CSSAnimationKey, &[CSSDeclaration])> {
        self.css_animations
            .iter()
            .filter(|(_, effect)| !effect.last_sample.is_empty())
            .map(|(key, effect)| (*key, effect.last_sample.as_slice()))
    }

    /// Check a retained paint record before allocating its replacement.
    pub(crate) fn Matches(&self, previous: &ImageAnimationSample) -> bool {
        self.published_property_flags == previous.flags
            && self.ImageSamples().eq(previous
                .animations
                .iter()
                .map(|(key, values)| (*key, values.as_slice())))
            && self.transitions.ImageSamples().eq(previous
                .transitions
                .iter()
                .map(|(node, values)| (*node, values.as_slice())))
    }

    /// Only a new paint record needs an owned sample.
    pub(crate) fn Capture(&self) -> ImageAnimationSample {
        ImageAnimationSample {
            animations: self
                .ImageSamples()
                .map(|(key, values)| (key, values.to_vec()))
                .collect(),
            transitions: self
                .transitions
                .ImageSamples()
                .map(|(node, values)| (node, values.to_vec()))
                .collect(),
            flags: self.published_property_flags.clone(),
        }
    }
}
