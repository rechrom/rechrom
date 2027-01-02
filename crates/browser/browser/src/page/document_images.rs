//! Responsive image sizes and document-image containers.
use layout::lifecycle::PaintInputScope as _;
use super::*;

/// Responsive auto sizes and document-image containers.
impl super::lifecycle::PageLifecycle<'_> {
    /// Publish HTMLImageElement's rendered auto-sizes width and run the same
    /// source reselection that ResizeObserver::OnResize triggers in Blink.
    /// The content-box width is unzoomed and rounded before it becomes the
    /// retained `last auto-sizes width`.
    pub(super) fn ReconcileResponsiveAutoSizes(&mut self) -> io::Result<()> {
        // ResizeObserverController::GatherObservations runs for every frame's
        // Document (LocalFrameView::RunResizeObserverSteps).
        for frame in self.state.MainFrame().FramesInTreeOrder() {
            if let Some(doc) = frame.CurrentDocument() {
                frame.ReconcileResponsiveAutoSizes(&doc)?;
            }
        }
        Ok(())
    }
}

impl super::local_frame::LocalFrame {
    /// The responsive auto sizes of this frame's Document `doc`.
    fn ReconcileResponsiveAutoSizes(&self, doc: &DocumentEngines) -> io::Result<()> {
        if self.Page().is_none() {
            return Ok(());
        }
        // ResizeObserverController::GatherObservations visits observer
        // targets only. Without a lazy-loaded auto-sized <img> target
        // (Document::ObserveForLazyLoadedAutoSizedImg) Blink has no such
        // observer, so no fragment walk runs.
        if !doc.document.borrow().GetDocument().HasLazyLoadedAutoSizedImages() {
            return Ok(());
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.ReconcileResponsiveAutoSizes");
        fn collect(
            document: &Document,
            node: layout::result::PaintFragmentView<'_>,
            output: &mut Vec<(usize, f64)>,
        ) {
            if node.Kind() == FragmentKind::kBox && node.ReplacedSize().is_some() {
                if let Some(index) = document.FindNodeById(node.NodeId()) {
                    if document.AllowsResponsiveImageAutoSizes(index) {
                        let zoom = node.EffectiveZoom().max(f32::MIN_POSITIVE);
                        let width = (node.ContentWidth() as f32 / zoom).round() as f64;
                        output.push((index, width));
                    }
                }
            }
            for child in node.GetChildren() {
                collect(document, child, output);
            }
        }

        // A candidate change can alter intrinsic geometry. Re-run the native
        // layout batch until the rounded content widths and selected sources
        // stabilize; a repeated width set ends it, as the container-query
        // lifecycle's convergence does.
        let mut observed = std::collections::HashSet::new();
        let mut iterations = 0usize;
        let mut responsive_images = 0usize;
        loop {
            let widths = {
                let _trace = browser_tracing::span("lifecycle", "Page.CollectResponsiveAutoSizes");
                let owner = doc.document.borrow();
                let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                let layout = doc.Layout().borrow();
                let Some(output) = layout.Fragments() else {
                    break;
                };
                let mut widths = Vec::new();
                collect(owner.GetDocument(), output.Root().expect("committed paint inputs"), &mut widths);
                widths
            };
            responsive_images = responsive_images.max(widths.len());
            if widths.is_empty() {
                break;
            }
            iterations += 1;
            let signature = widths
                .iter()
                .map(|(node, width)| (*node, width.to_bits()))
                .collect::<Vec<_>>();
            if !observed.insert(signature) {
                break;
            }
            let width_changed = {
                let _trace = browser_tracing::span("lifecycle", "Page.PublishResponsiveAutoSizes");
                doc.document.Update(document::DocumentUpdate::ResponsiveImages(&widths))
            };
            if !width_changed {
                break;
            }
            let selection_changed = {
                let _trace = browser_tracing::span("lifecycle", "Page.ReselectResponsiveImages");
                let Some(resources) = doc.Resources() else {
                    break;
                };
                resources.QueueReferencedImages()?
            };
            if !selection_changed {
                break;
            }
            let _trace = browser_tracing::span("lifecycle", "Page.RelayoutResponsiveImages");
            // The frame's Document::UpdateStyleAndLayout step.
            self.UpdateStyleAndLayout(LayoutUpdateKind::Paint);
        }
        trace.set("iterations", iterations as f64);
        trace.set("responsive_images", responsive_images as f64);
        Ok(())
    }
}

/// Document-image containers belong to the embedding LayoutObject's
/// Document (layout_image_resource.cc:209-235, style_fetched_image.cc:230-245).
/// EmbeddedContentPainter paints child views into the same recording
/// (embedded_content_painter.cc:58-93), not the same resource catalog.
impl super::lifecycle::PageLifecycle<'_> {

    /// Resolve the per-use SVG viewport after Layout has produced the replaced
    /// content rectangle and before Paint snapshots image resources. Blink
    /// creates SVGImageForContainer from this same LayoutImageResource size.
    /// Each distinct ContainerKey is retained as an immutable resource
    /// variant. Paint binds each image display item to its exact key, avoiding
    /// the resource-wide last-use-wins behavior.
    pub(super) fn ConfigureDocumentImageContainers(&self, doc: &DocumentEngines) -> io::Result<bool> {
        fn collect(
            node: layout::result::PaintFragmentView<'_>,
            images: &[layout::values::PaintImage],
            device_pixel_ratio: f64,
            preferred_color_scheme: u8,
            output: &mut BTreeMap<u64, Vec<image_resource::ContainerKey>>,
        ) {
            // Only a LayoutReplaced has replaced content; other fragments
            // are passed over without reading (and so creating) their
            // paint sidecars.
            if !node.IsLayoutReplaced() {
                for child in node.GetChildren() {
                    collect(child, images, device_pixel_ratio, preferred_color_scheme, output);
                }
                return;
            }
            if let (Some(id), Some(replaced)) = (
                node.ImageResourceId(),
                node.ReplacedSize(),
            ) {
                if let Some(image) = images
                    .iter()
                    .find(|image| image.id == id)
                    .filter(|image| image.IsDocumentImage())
                {
                    let zoom = f64::from(node.EffectiveZoom()).max(f64::MIN_POSITIVE);
                    let width = (replaced.0 / zoom).round().max(1.0) as u32;
                    let height = (replaced.1 / zoom).round().max(1.0) as u32;
                    let mut key =
                        image_resource::ContainerKey::new(width, height, zoom, device_pixel_ratio);
                    // StyleEngine::ResolveColorSchemeForEmbedding reads the
                    // embedding element's computed color-scheme.
                    key.preferred_color_scheme =
                        node.EmbeddingColorScheme().unwrap_or(preferred_color_scheme);
                    key.preferred_color_scheme_is_explicit = true;
                    if let Some(current) = &image.document_container_key {
                        key.view_specification = current.view_specification.clone();
                    }
                    let keys = output.entry(id).or_default();
                    if !keys.contains(&key) {
                        keys.push(key);
                    }
                }
            }
            for child in node.GetChildren() {
                collect(
                    child,
                    images,
                    device_pixel_ratio,
                    preferred_color_scheme,
                    output,
                );
            }
        }
        let preferred_color_scheme = match self.state.settings.preferred_color_scheme.get() {
            PreferredColorScheme::kDark => 1,
            _ => 0,
        };
        let Some(resources) = doc.Resources() else {
            return Ok(false);
        };
        let requirements = {
            let images = resources.Images();
            let mut requirements = BTreeMap::new();
            // Only document (SVG) images have per-container variants
            // (SVGImageForContainer); without one the walk finds nothing.
            if images.iter().any(|image| image.IsDocumentImage()) {
                let _document_lease = LeaseLayoutDocument(&doc.document);
                let layout = doc.Layout().borrow();
                let output = layout
                    .Fragments()
                    .expect("document image containers need the resident layout result");
                collect(
                    output.Root().expect("committed paint inputs"),
                    &images,
                    self.state.FrameEnvironment().device_pixel_ratio,
                    preferred_color_scheme,
                    &mut requirements,
                );
            }
            requirements
        };
        let mut client = doc.ResourceClient();
        for (resource_id, requirements) in requirements {
            for container in requirements {
                if DocumentImageVariantPublished(&resources, resource_id, &container) != Some(false) {
                    continue;
                }
                resources.ConfigureDocumentImageContainer(
                    resource_id,
                    container,
                    preferred_color_scheme,
                    &mut client,
                )?;
            }
        }
        // The configured variants reach the LayoutObjects that observe the
        // images (ImageResourceObserver::ImageChanged); the resident result
        // paints with the new catalog.
        Ok(ImagesChangedOnLayout(doc, &resources))
    }

    pub(super) fn ConfigurePaintDocumentImageContainers<'a>(
        &self,
        documents: impl Iterator<Item = &'a DocumentEngines>,
        mut requirements: Vec<(image_resource::ImageId, image_resource::ContainerKey)>,
    ) -> io::Result<bool> {
        if requirements.is_empty() {
            return Ok(false);
        }
        let preferred_color_scheme = match self.state.settings.preferred_color_scheme.get() {
            PreferredColorScheme::kDark => 1,
            _ => 0,
        };
        for (_, container) in &mut requirements {
            if !container.preferred_color_scheme_is_explicit {
                container.preferred_color_scheme = preferred_color_scheme;
                container.preferred_color_scheme_is_explicit = true;
            }
        }
        // Resource contexts share the ImageId sequence across the frame tree.
        // Only the embedding Document can publish a variant and notify the
        // LayoutObjects observing it. Stop once all uses have an owner.
        let mut remaining = requirements.len();
        let mut changed = false;
        for doc in documents {
            let Some(resources) = doc.Resources() else { continue };
            let mut owns_image = false;
            for (id, container) in &requirements {
                let Some(published) = DocumentImageVariantPublished(&resources, *id, container) else {
                    continue;
                };
                remaining -= 1;
                owns_image = true;
                if !published {
                    changed |= resources.ConfigureDocumentImageContainer(
                        *id,
                        container.clone(),
                        preferred_color_scheme,
                        &mut doc.ResourceClient(),
                    )?;
                }
            }
            // Rebind this LayoutView before the one shared re-recording, so
            // PrePaint sees its clients' dirty bits and the exact records.
            if owns_image {
                changed |= ImagesChangedOnLayout(doc, &resources);
            }
            if remaining == 0 {
                break;
            }
        }
        Ok(changed)
    }
}

/// None if the Document has no SVGImage with this ID. Otherwise report
/// whether its catalog already holds the exact SVGImageForContainer record.
fn DocumentImageVariantPublished(
    resources: &DocumentResourceFetcher,
    resource_id: image_resource::ImageId,
    container: &image_resource::ContainerKey,
) -> Option<bool> {
    let images = resources.Images();
    let image = images.iter().find(|image| image.id == resource_id)?;
    let image_resource::PaintImageContent::Document(content) = &image.content else {
        return None;
    };
    Some(content.exact_record_for(container).is_some())
}

/// ImageResourceContent::NotifyObservers for the Document's catalog after
/// its container variants changed during Paint: the resident LayoutView
/// result paints with the new catalog in place and the clients whose entry
/// changed are invalidated for the re-recording PrePaint
/// (ImageResourceObserver::ImageChanged). Layout itself takes the catalog
/// (`LayoutMutation::ImagesChanged`) at the next rendering update, so a
/// variant that changes intrinsic geometry relays out then, not inside this
/// Paint. Returns whether the resources changed.
fn ImagesChangedOnLayout(doc: &DocumentEngines, resources: &DocumentResourceFetcher) -> bool {
    let images = resources.Images();
    let (previous, next) = {
        let layout = doc.Layout().borrow();
        let updated = layout.WithPaintInput(|output| {
            let previous = output.DocumentResources()?.clone();
            if Arc::ptr_eq(&previous.images, &images) {
                return None;
            }
            let mut next = PaintResources::clone(&previous);
            next.images = images;
            let next = Arc::new(next);
            output.SetDocumentResources(next.clone()).then_some((previous, next))
        });
        let Some(pair) = updated.flatten() else { return false };
        pair
    };
    doc.Layout().borrow_mut().UpdateFrame(
        layout::mutation::FrameUpdate::PaintResources(&[previous], &next),
    );
    true
}

impl super::lifecycle::PageLifecycle<'_> {
    /// IntersectionObserver now handles deferred HTML images. Only style
    /// dependencies first exposed after discovery need late admission here.
    pub(super) fn StartUndiscoveredStyleImages(&self) -> io::Result<()> {
        for frame in self.state.MainFrame().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            let Some(resources) = doc.Resources() else {
                continue;
            };
            if resources.HasViewportImageWork()
                && doc.discovered_style_image_revision.get()
                    != doc.document.borrow().GetDocument().StyleImageReferenceRevision()
            {
                resources.StartUndiscoveredStyleImages(doc.Layout())?;
            }
        }
        Ok(())
    }
}
