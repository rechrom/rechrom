//! Window-local ownership of saved tab frames and independent card images.
use crate::Document;
use std::collections::{BTreeSet, VecDeque};

/// FrameEvictionManager::AddFrame, LockFrame, UnlockFrame and CullUnlockedFrames
/// (components/viz/client/frame_eviction_manager.cc:74-115,155-169). The single
/// selected tab has a reserved slot even while its first frame is in flight.
/// Toolbar, overlays and navigation fallbacks never enter the unlocked list.
pub(super) struct FrameEvictionManager {
    capacity: usize,
    unlocked: VecDeque<Document>,
    // Late submissions cannot displace a newer entry while still hidden.
    evicted: BTreeSet<Document>,
}

impl FrameEvictionManager {
    pub(super) fn new(limit: usize) -> Self {
        Self {
            capacity: limit.saturating_sub(1),
            unlocked: VecDeque::new(),
            evicted: BTreeSet::new(),
        }
    }

    pub(super) fn was_evicted(&self, document: Document) -> bool {
        self.evicted.contains(&document)
    }

    pub(super) fn retain_background(&mut self, background: &[Document]) {
        self.evicted.retain(|doc| background.contains(doc));
        self.unlocked.retain(|doc| background.contains(doc));
    }

    pub(super) fn is_saved(&self, doc: Document) -> bool {
        self.unlocked.contains(&doc)
    }

    pub(super) fn unlock(&mut self, document: Document) -> Option<Document> {
        if self.unlocked.contains(&document) {
            return None;
        }
        self.unlocked.push_back(document);
        if self.unlocked.len() > self.capacity {
            let victim = self.unlocked.pop_front()?;
            self.evicted.insert(victim);
            return Some(victim);
        }
        None
    }
}

// The switcher displays a 150 CSS px wide card. Cap both axes, preserve
// aspect ratio and never enlarge a smaller source.
pub(super) fn thumbnail_size(width: u32, height: u32) -> Option<(u32, u32)> {
    if width == 0 || height == 0 {
        return None;
    }
    let scale = (300.0 / f64::from(width))
        .min(640.0 / f64::from(height))
        .min(1.0);
    let scaled = |n| (f64::from(n) * scale).round().max(1.) as u32;
    Some((scaled(width), scaled(height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_slot_and_unlock_order() {
        let mut frames = FrameEvictionManager::new(1);
        assert_eq!(frames.unlock((1, 1)), Some((1, 1)));
        let mut frames = FrameEvictionManager::new(3);
        assert_eq!(frames.unlock((1, 1)), None);
        assert_eq!(frames.unlock((2, 1)), None);
        assert_eq!(frames.unlock((1, 1)), None);
        assert_eq!(frames.unlock((3, 1)), Some((1, 1)));
    }

    #[test]
    fn thumbnail_geometry() {
        assert_eq!(thumbnail_size(0, 10), None);
        assert_eq!(thumbnail_size(1200, 2400), Some((300, 600)));
        assert_eq!(thumbnail_size(200, 1600), Some((80, 640)));
        assert_eq!(thumbnail_size(180, 100), Some((180, 100)));
    }
}
