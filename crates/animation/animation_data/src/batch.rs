//! One paint batch belongs to the Document, across all sampling sources.
use crate::{AnimationOutput, AnimationStyleSample, PaintMutation};
use std::collections::BTreeSet;

pub struct PaintBatch {
    targeted_nodes: BTreeSet<u64>,
    targeted_batch_compatible: bool,
}

impl Default for PaintBatch {
    fn default() -> Self {
        Self {
            targeted_nodes: BTreeSet::new(),
            targeted_batch_compatible: true,
        }
    }
}
impl PaintBatch {
    pub fn Invalidate(&mut self) {
        self.targeted_nodes.clear();
        self.targeted_batch_compatible = false;
    }
    pub fn Commit(&mut self) {
        self.targeted_nodes.clear();
        self.targeted_batch_compatible = true;
    }

    pub fn RecordDocumentSamples(&mut self, output: &mut AnimationOutput) {
        use crate::DocumentMutation;
        let samples = output
            .document
            .iter()
            .filter_map(|mutation| match mutation {
                DocumentMutation::ApplyStyleBatch(samples) => Some(samples.as_slice()),
                _ => None,
            })
            .flatten();
        self.Record(samples, &mut output.paint);
    }
    /// The same classification applies to CSS, transition, script and externally
    /// supplied samples until the document commits its paint batch.
    fn Record<'a>(
        &mut self,
        samples: impl Iterator<Item = &'a AnimationStyleSample>,
        paint: &mut Vec<PaintMutation>,
    ) {
        let mut seen = false;
        for sample in samples {
            seen = true;
            if !self.targeted_batch_compatible
                || sample.declarations.iter().any(|declaration| {
                    !matches!(
                        declaration.property.as_str(),
                        "opacity" | "transform" | "transform-origin"
                    )
                })
            {
                self.Invalidate();
                break;
            }
            self.targeted_nodes.insert(sample.node_id);
        }
        if seen {
            paint.push(PaintMutation::SetTargetedProperties {
                node_ids: self.targeted_nodes.iter().copied().collect(),
            });
        }
    }
}
