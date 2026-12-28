//! Window-local ownership of saved tab frames and independent card images.
use super::{Display, Document, Scene, SurfaceUpdate, Thumbnail};
use renderer_skia::{PixelFormat, PixelStorage, RenderTarget, RendererSkiaBackend};
use std::{
    collections::{BTreeSet, VecDeque},
    io,
};
use viz::adapter::{DeviceRect, SurfaceId};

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

    fn unlock(&mut self, document: Document) -> Option<Document> {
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

impl Display {
    pub(super) fn UpdateTabFrames(&mut self, next: &Scene) {
        self.ReleaseThumbnails(&next.live_documents);
        self.frames
            .evicted
            .retain(|doc| next.background_documents.contains(doc));
        self.frames
            .unlocked
            .retain(|doc| next.background_documents.contains(doc));
        for &doc in &next.background_documents {
            if self.pages.contains_key(&doc) && !self.frames.unlocked.contains(&doc) {
                self.SaveTabFrame(doc);
            }
        }
        if next.tab_switcher_open {
            if let Some(doc) = next.active_document {
                if self
                    .scene
                    .as_ref()
                    .is_none_or(|old| !old.tab_switcher_open || old.active_document != Some(doc))
                {
                    self.CaptureThumbnail(doc);
                }
            }
        }
    }

    pub(super) fn OnNewTabSurface(&mut self, doc: Document) {
        let Some(scene) = &self.scene else { return };
        if scene.background_documents.contains(&doc) {
            // The first frame may arrive after WasHidden.
            self.SaveTabFrame(doc);
        } else if scene.tab_switcher_open && scene.active_document == Some(doc) {
            self.CaptureThumbnail(doc);
        }
    }

    fn SaveTabFrame(&mut self, doc: Document) {
        self.CaptureThumbnail(doc);
        if let Some(victim) = self.frames.unlock(doc) {
            if let Some(page) = self.pages.remove(&victim) {
                // DelegatedFrameHost::ContinueDelegatedFrameEviction
                // (delegated_frame_host.cc:446-527). Forget this binding only.
                (page.surface_changed)(SurfaceUpdate::Evicted(page.surface));
                self.DestroyPageSurface(page);
            }
        }
    }

    pub(super) fn ReleaseThumbnails(&mut self, live: &[Document]) {
        self.thumbnails.retain(|doc, image| {
            if live.contains(doc) {
                return true;
            }
            self.window.release_thumbnail(&mut self.viz, image.surface);
            false
        });
    }

    // ThumbnailTabHelper::CaptureThumbnailOnTabBackgrounded
    // (chrome/browser/ui/thumbnails/thumbnail_tab_helper.cc:241-274).
    // Copy just the WebContents subtree before its frame can be evicted.
    fn CaptureThumbnail(&mut self, doc: Document) {
        let Some(page) = self.pages.get(&doc) else {
            return;
        };
        let Some((width, height)) = thumbnail_size(page.viewport.width, page.viewport.height)
        else {
            return;
        };
        let Ok(pixels) = self.CopyTabSurface(page.surface, width, height) else {
            return;
        };
        let surface = SurfaceId(self.next_surface);
        self.next_surface = self.next_surface.wrapping_add(1).max(1);
        let image = Thumbnail {
            surface,
            width,
            height,
        };
        if self
            .window
            .submit_thumbnail(&mut self.viz, image, &pixels)
            .is_err()
        {
            return;
        }
        if let Some(old) = self.thumbnails.insert(doc, image) {
            self.window.release_thumbnail(&mut self.viz, old.surface);
        }
        (page.surface_changed)(SurfaceUpdate::Thumbnail(image));
    }

    pub(super) fn CopyTabSurface(
        &self,
        surface: SurfaceId,
        width: u32,
        height: u32,
    ) -> io::Result<PixelStorage> {
        let rect = DeviceRect::FromXYWH(0, 0, width as i32, height as i32);
        let mut copy = self
            .viz
            .AggregateForCopy(surface, rect)
            .map_err(io::Error::other)?;
        // Pass backings and draw receipts are private to this copy. They
        // must not displace the retained window passes or pin source tiles.
        let mut renderer = renderer::Renderer::new(RendererSkiaBackend::default());
        let (_, output) = renderer.Render(
            &mut copy,
            RenderTarget {
                width,
                height,
                pixels: PixelStorage::owned(vec![0; (width * height) as usize]),
                format: PixelFormat::Bgra8888,
                row_stride: width as usize,
                framebuffer_damage: rect,
            },
        )?;
        Ok(output.pixels)
    }
}

// The switcher displays a 150 CSS px wide card. Cap both axes, preserve
// aspect ratio and never enlarge a smaller source.
fn thumbnail_size(width: u32, height: u32) -> Option<(u32, u32)> {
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
