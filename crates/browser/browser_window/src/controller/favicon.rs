//! Desktop ContentFaviconDriver / FaviconHandler. The per-document endpoint
//! uses only the Page's candidate and image download ports. BrowserWindow routes
//! the resulting bitmap with the same (tab, generation) envelope as the title.
use foundation::StableSort;
use crate::controller::viewport::Viewport;
use browser::page::{IconURL, ImageDownload, Page};
use image_resource::ImmutableImageBitmap;

#[derive(Default)]
pub struct FaviconHandler {
    version: Option<((u128, u64), Viewport)>,
    candidates: Vec<IconURL>,
    next: usize,
    download: Option<ImageDownload>,
    best: Option<(f32, ImmutableImageBitmap)>,
}

// components/favicon_base/select_favicon_frames.cc:57-104. Score at the
// current display scale. Exact matches win, then prefer downscaling.
fn score((w, h): (u32, u32), size: u32) -> f32 {
    if (w, h) == (size, size) || (w, h) == (0, 0) {
        return 1.;
    }
    let edge = (w as f32 + h as f32) / 2.;
    if w.max(h) >= size.saturating_mul(8) {
        (size as f32 / edge).min(1.) * 0.01
    } else if w.min(h) >= size {
        0.15 + size as f32 / edge * 0.01
    } else {
        0.1 + (edge / size as f32).min(1.) * 0.01
    }
}

fn candidate_score(icon: &IconURL, size: u32) -> f32 {
    if icon.sizes.is_empty() {
        return 1.;
    }
    icon.sizes
        .iter()
        .map(|&s| score(s, size))
        .fold(0., f32::max)
}

impl FaviconHandler {
    // favicon_handler.cc:121-151,333-368,454-472,726-744. Only a changed
    // candidate set replaces an in-flight request. A failed candidate advances
    // to the next one. No repaint or timer is needed to deliver completions.
    pub fn update(
        &mut self,
        page: &Page,
        viewport: Viewport,
    ) -> Option<Option<ImmutableImageBitmap>> {
        let (root, version) = page.IconURLVersion()?;
        let key = ((root, version), viewport);
        let size = (16. * viewport.scale).ceil().max(1.) as u32;
        if self.version != Some(key) {
            let same_document = self
                .version
                .is_some_and(|((id, _), v)| id == root && v.scale == viewport.scale);
            self.version = Some(key);
            let mut candidates = page.IconURLs();
            candidates
                .stable_sort_by(|a, b| candidate_score(b, size).total_cmp(&candidate_score(a, size)));
            if !same_document || candidates != self.candidates {
                self.candidates = candidates;
                self.download = None;
                self.best = None;
                self.next = 0;
            } else if self.download.is_none() {
                return None;
            }
        } else if self.download.is_none() {
            return None;
        }
        loop {
            if let Some(download) = &self.download {
                let std::task::Poll::Ready(result) = page.ImageDownloadResult(download) else {
                    return None;
                };
                self.download = None;
                if let Some(bitmap) = result {
                    let value = score((bitmap.width, bitmap.height), size);
                    if self.best.as_ref().is_none_or(|(best, _)| value > *best) {
                        self.best = Some((value, bitmap));
                    }
                }
            }
            let Some(candidate) = self.candidates.get(self.next) else {
                break;
            };
            if self
                .best
                .as_ref()
                .is_some_and(|(best, _)| *best >= candidate_score(candidate, size))
            {
                break;
            }
            self.next += 1;
            self.download = page.DownloadImage(&candidate.url, size);
        }
        Some(self.best.take().map(|(_, bitmap)| bitmap))
    }
}
