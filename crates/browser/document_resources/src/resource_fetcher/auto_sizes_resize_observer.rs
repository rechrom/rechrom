// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The ResizeObserver delegate of Document::ObserveForLazyLoadedAutoSizedImg
//! (third_party/blink/renderer/core/dom/document.cc,
//! LazyLoadedAutoSizedImgResizeObserverDelegate, at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15).
//!
//! HTMLImageElement::SetBestFitURLAndDPRFromImageCandidate observes every
//! `loading=lazy sizes=auto` image with the Document's one ResizeObserver
//! (the Document records the targets: `HasLazyLoadedAutoSizedImages`). The
//! observer runs with the frame's other ResizeObservers in
//! LocalFrameView::RunResizeObserverSteps (local_frame_view.cc); its
//! delegate's OnResize calls HTMLImageElement::OnResize for each entry,
//! which stores the new auto-sizes width (UpdateLastAutoSizesWidth) and
//! reselects the source (SelectSourceURL(kUpdateSizeChanged)). A changed
//! selection loads the new candidate, whose completion invalidates layout;
//! RunResizeObserverSteps' depth loop observes the resulting size again.
use super::*;
use resize_observer::{ResizeObserverDelegate, ResizeObserverEntry};
use std::rc::Weak;

/// LazyLoadedAutoSizedImgResizeObserverDelegate (document.cc).
pub struct LazyLoadedAutoSizedImgResizeObserverDelegate {
    fetcher: Weak<DocumentResourceFetcher>,
    // A source reselection failure cannot return through
    // ResizeObserver::Delegate::OnResize; the frame takes it after delivery.
    error: RefCell<Option<io::Error>>,
}

impl LazyLoadedAutoSizedImgResizeObserverDelegate {
    /// The delegate of `fetcher`'s Document's auto-sizes ResizeObserver.
    pub fn new(fetcher: &Rc<DocumentResourceFetcher>) -> Rc<Self> {
        Rc::new(Self {
            fetcher: Rc::downgrade(fetcher),
            error: RefCell::new(None),
        })
    }
    /// The source reselection error of the last delivery, if any.
    pub fn TakeError(&self) -> Option<io::Error> {
        self.error.borrow_mut().take()
    }
}

impl ResizeObserverDelegate for LazyLoadedAutoSizedImgResizeObserverDelegate {
    fn OnResize(&self, entries: &[ResizeObserverEntry]) {
        let Some(fetcher) = self.fetcher.upgrade() else {
            return;
        };
        // HTMLImageElement::OnResize -> UpdateLastAutoSizesWidth: the
        // rounded content-box width, already divided by the effective zoom
        // (ResizeObserverEntry's contentRect, ResizeObserverUtilities::
        // ComputeZoomAdjustedBox).
        let changed = {
            let mut owner = fetcher.document.borrow_mut();
            let document = owner.GetDocumentMut();
            entries.iter().fold(false, |changed, entry| {
                let Some(index) = document.FindNodeById(entry.target.NodeId()) else {
                    return changed;
                };
                if !document.AllowsResponsiveImageAutoSizes(index) {
                    return changed;
                }
                let width = entry.geometry.content_rect[2].round();
                document.SetResponsiveImageAutoSize(index, width) || changed
            })
        };
        if !changed {
            return;
        }
        // SelectSourceURL(ImageLoader::kUpdateSizeChanged) for the images
        // whose auto-sizes width changed.
        let _trace = browser_tracing::span("lifecycle", "Document.ReselectAutoSizedImages");
        if let Err(error) = fetcher.QueueReferencedImages() {
            *self.error.borrow_mut() = Some(error);
        }
    }
}
