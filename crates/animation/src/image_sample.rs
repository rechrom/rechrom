// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! SVGImage::PaintRecordForCurrentFrame (svg_image.cc:457-498).
//! Compare the effects already sampled by the animation engine without
//! advancing the document clock or interpolating a second time.

use super::{AnimationEngine, AnimationPropertyFlags, CSSAnimationKey, CSSAnimationState};
use cssom::CSSDeclaration;

/// Values that reached the image document's animation cascade. A media
/// change can recreate effects with new IDs while producing the same values
/// for a given container. Keep list order, origin and target identity.
#[derive(Default, PartialEq)]
pub struct ImageAnimationSample {
    animations: Vec<(CSSAnimationKey, Vec<CSSDeclaration>)>,
    transitions: Vec<(u64, Vec<CSSDeclaration>)>,
    flags: Vec<AnimationPropertyFlags>,
}

impl CSSAnimationState {
    fn ImageSamples(&self) -> impl Iterator<Item = (CSSAnimationKey, &[CSSDeclaration])> {
        self.css_animations
            .iter()
            .filter(|(_, effect)| !effect.last_sample.is_empty())
            .map(|(key, effect)| (*key, effect.last_sample.as_slice()))
    }
}

impl AnimationEngine {
    /// Check a retained paint record before allocating its replacement.
    pub fn MatchesImageSample(&self, previous: &ImageAnimationSample) -> bool {
        let Some(css) = self.css.first() else {
            return previous == &ImageAnimationSample::default();
        };
        css.published_property_flags == previous.flags
            && css.ImageSamples().eq(previous
                .animations
                .iter()
                .map(|(key, values)| (*key, values.as_slice())))
            && css.transitions.ImageSamples().eq(previous
                .transitions
                .iter()
                .map(|(node, values)| (*node, values.as_slice())))
    }

    /// Only a new paint record needs an owned sample.
    pub fn ImageSample(&self) -> ImageAnimationSample {
        let Some(css) = self.css.first() else {
            return ImageAnimationSample::default();
        };
        ImageAnimationSample {
            animations: css
                .ImageSamples()
                .map(|(key, values)| (key, values.to_vec()))
                .collect(),
            transitions: css
                .transitions
                .ImageSamples()
                .map(|(node, values)| (node, values.to_vec()))
                .collect(),
            flags: css.published_property_flags.clone(),
        }
    }
}
