// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! The priority part of ResourceFetcher::UpdateImagePrioritiesAndSpeculativeDecodes
//! (platform/loader/fetch/resource_fetcher.cc:2939-3034 at 6c1d401f).
use super::*;

impl PendingImage {
    // ResourceFetcher::UpdateImagePrioritiesAndSpeculativeDecodes
    // (resource_fetcher.cc:2956-2967,3018-3028). Read the shared request's
    // priority so another observer of the same transfer cannot lower it.
    fn CanBoostPriority(&self) -> bool {
        use image_resource::media_timing::RequestPriority;
        self.resource.Status() == loader::fetch::ResourceLoadStatus::kLoading
            && !matches!(
                self.resource
                    .MediaResourceInfo()
                    .and_then(|info| info.RequestPriority()),
                Some(RequestPriority::High | RequestPriority::VeryHigh)
            )
    }

    pub(super) fn BoostPriority(&mut self) -> bool {
        if !self.CanBoostPriority() {
            return false;
        }
        self.resource
            .SetPriority(loader::network::ResourceLoadPriority::High);
        true
    }
}

impl DocumentResourceFetcher {
    /// LocalFrameView::PerformPostLayoutTasks (local_frame_view.cc:1914).
    /// Re-evaluate requests in flight at layout time. IntersectionObserver
    /// may start new lazy requests later, independently of this step.
    pub fn UpdateImagePriorities(&self, layout: &RefCell<dyn layout::lifecycle::ILayoutEngine>) {
        if self.pending_images.borrow().is_empty() {
            return;
        }
        let mut trace = browser_tracing::span("loading", "ResourceFetcher.UpdateImagePriorities");
        let mut visible = Vec::new();
        {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let _lease = layout::lifecycle::DocumentLease::new(document);
            let layout = layout.borrow();
            let Some(output) = layout.Query().Output() else {
                return;
            };
            // ImageResourceContent::UpdateResourceInfoFromObservers
            // (image_resource_content.cc:218-280). One visible observer
            // suffices. Both DOM and style have reverse client indexes.
            let mut visibility = HashMap::new();
            let mut is_visible = |index: usize| {
                *visibility.entry(index).or_insert_with(|| {
                    document.IsConnectedToDocument(index)
                        && output
                            .Node(document.Node(index).Id())
                            .is_some_and(|node| node.IsVisibleForResourcePriority())
                })
            };
            for (index, image) in self.pending_images.borrow().iter().enumerate() {
                if !image.CanBoostPriority() {
                    continue;
                }
                let visible_html = image.content.Observers().iter().any(|observer| {
                    !observer.IsLazyDeferred()
                        && observer
                            .Element()
                            .Index(document)
                            .is_some_and(&mut is_visible)
                });
                // PrepareDocumentImageRequest uses NoCors. A crossorigin
                // element with the same URL owns a different request.
                if visible_html
                    || (!image.content.CORSEnabled()
                        && document
                            .StyleImageConsumersFor(&image.source)
                            .any(&mut is_visible))
                {
                    visible.push(index);
                }
            }
        }
        // Release Layout and Document before notifying the transport.
        let mut pending = self.pending_images.borrow_mut();
        let mut prioritized = 0;
        for index in visible {
            if pending[index].BoostPriority() {
                prioritized += 1;
            }
        }
        trace.set("prioritized", prioritized as f64);
    }

    /// A style attached after resource discovery can have a new dependency
    /// before the next discovery pass. Preserve non-blocking admission for
    /// visible clients without inspecting the geometry of admitted sources.
    pub fn StartUndiscoveredStyleImages(
        &self,
        layout: &RefCell<dyn layout::lifecycle::ILayoutEngine>,
    ) -> io::Result<usize> {
        let mut sources = HashSet::new();
        {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let _lease = layout::lifecycle::DocumentLease::new(document);
            let layout = layout.borrow();
            let Some(output) = layout.Query().Output() else {
                return Ok(0);
            };
            let admitted = self.loaded_image_sources.borrow();
            for (index, referenced) in document.ReferencedStyleImageConsumers() {
                let mut missing = referenced
                    .iter()
                    .filter(|source| !source.is_empty() && !admitted.contains(source.as_str()))
                    .peekable();
                if missing.peek().is_some()
                    && document.IsConnectedToDocument(index)
                    && output
                        .Node(document.Node(index).Id())
                        .is_some_and(|node| node.IsVisibleForResourcePriority())
                {
                    sources.extend(missing.cloned());
                }
            }
        }
        let (started, prioritized) = self.StartVisibleImageSources(&sources)?;
        Ok(started + prioritized)
    }
}
