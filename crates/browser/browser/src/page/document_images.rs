//! Responsive image sizes and document-image containers.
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
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            if let Some(doc) = frame.CurrentDocument() {
                frame.ReconcileResponsiveAutoSizes(&doc)?;
            }
        }
        Ok(())
    }
}

impl super::local_frame::LocalFrame {
    /// The responsive auto sizes of this frame's Document `doc`.
    fn ReconcileResponsiveAutoSizes(&self, doc: &FrameDocument) -> io::Result<()> {
        let Some(page) = self.Page() else {
            return Ok(());
        };
        // ResizeObserverController::GatherObservations visits observer
        // targets only. Without a lazy-loaded auto-sized <img> target
        // (Document::ObserveForLazyLoadedAutoSizedImg) Blink has no such
        // observer, so no fragment walk runs.
        if !doc.engines.document.borrow().GetDocument().HasLazyLoadedAutoSizedImages() {
            return Ok(());
        }
        let mut trace = browser_tracing::span("lifecycle", "Page.ReconcileResponsiveAutoSizes");
        fn collect(
            document: &Document,
            node: PaintFragmentCursor<'_>,
            output: &mut Vec<(usize, f64)>,
        ) {
            if node.ViewKind() == FragmentKind::kBox && node.ViewReplacedContent().is_some() {
                if let Some(index) = document.FindNodeById(node.ViewNodeId()) {
                    if document.AllowsResponsiveImageAutoSizes(index) {
                        let zoom = node.paint.EffectiveZoom().max(f32::MIN_POSITIVE);
                        let width = (node.ViewContentSize().width as f32 / zoom).round() as f64;
                        output.push((index, width));
                    }
                }
            }
            for child in node.Children() {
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
                let owner = doc.engines.document.borrow();
                let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                let layout = doc.Layout().borrow();
                let Some(output) = layout.GetLayoutResult() else {
                    break;
                };
                let mut widths = Vec::new();
                collect(owner.GetDocument(), output.PaintCursor(), &mut widths);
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
                let mut owner = doc.engines.document.borrow_mut();
                let document = owner.GetDocumentMut();
                widths.into_iter().fold(false, |changed, (node, width)| {
                    document.SetResponsiveImageAutoSize(node, width) || changed
                })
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
            page.UpdateFrameStyleAndLayout(self, doc, LayoutUpdateKind::Paint);
        }
        trace.set("iterations", iterations as f64);
        trace.set("responsive_images", responsive_images as f64);
        Ok(())
    }
}

/// Document-image containers of the main frame's Document.
impl super::lifecycle::PageLifecycle<'_> {

    /// Resolve the per-use SVG viewport after Layout has produced the replaced
    /// content rectangle and before Paint snapshots image resources. Blink
    /// creates SVGImageForContainer from this same LayoutImageResource size.
    /// Each distinct ContainerKey is retained as an immutable resource
    /// variant. Paint binds each image display item to its exact key, avoiding
    /// the resource-wide last-use-wins behavior.
    pub(super) fn ConfigureDocumentImageContainers(&mut self) -> io::Result<bool> {
        fn collect(
            node: PaintFragmentCursor<'_>,
            images: &[layout::values::PaintImage],
            device_pixel_ratio: f64,
            preferred_color_scheme: u8,
            output: &mut BTreeMap<u64, Vec<image_resource::ContainerKey>>,
        ) {
            // Only a LayoutReplaced has replaced content; other fragments
            // are passed over without reading (and so creating) their
            // paint sidecars.
            if !node.IsLayoutReplaced() {
                for child in node.Children() {
                    collect(child, images, device_pixel_ratio, preferred_color_scheme, output);
                }
                return;
            }
            if let (Some(id), Some(replaced)) = (
                node.DocumentStyleResources().image_resource_id,
                node.ViewReplacedContent().as_ref(),
            ) {
                if let Some(image) = images
                    .iter()
                    .find(|image| image.id == id)
                    .filter(|image| image.IsDocumentImage())
                {
                    let zoom = f64::from(node.paint.EffectiveZoom()).max(f64::MIN_POSITIVE);
                    let width = (replaced.size.width / zoom).round().max(1.0) as u32;
                    let height = (replaced.size.height / zoom).round().max(1.0) as u32;
                    let mut key =
                        image_resource::ContainerKey::new(width, height, zoom, device_pixel_ratio);
                    // StyleEngine::ResolveColorSchemeForEmbedding reads the
                    // embedding element's computed color-scheme.
                    let style = node.Style();
                    key.preferred_color_scheme = if style.ColorSchemeFlagsIsNormal() {
                        preferred_color_scheme
                    } else {
                        u8::from(matches!(
                            style.UsedColorScheme(),
                            layout_style::style::color_scheme::mojom::blink::ColorScheme::kDark
                        ))
                    };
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
            for child in node.Children() {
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
        let Some(main) = self.state.MainFrame().CurrentDocument() else {
            return Ok(false);
        };
        let resources = main.Resources().expect("main Document resources");
        let requirements = {
            let images = resources.Images();
            let mut requirements = BTreeMap::new();
            // Only document (SVG) images have per-container variants
            // (SVGImageForContainer); without one the walk finds nothing.
            if images.iter().any(|image| image.IsDocumentImage()) {
                let _document_lease = LeaseLayoutDocument(&main.engines.document);
                let layout = main.Layout().borrow();
                let output = layout
                    .GetLayoutResult()
                    .expect("document image containers need the resident layout result");
                collect(
                    output.PaintCursor(),
                    &images,
                    self.state.FrameEnvironment().device_pixel_ratio,
                    preferred_color_scheme,
                    &mut requirements,
                );
            }
            requirements
        };
        let mut client = main.ResourceClient();
        for (resource_id, requirements) in requirements {
            for container in requirements {
                if DocumentImageVariantPublished(&resources, resource_id, &container) {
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
        Ok(ImagesChangedOnLayout(&main, &resources))
    }

    pub(super) fn ConfigurePaintDocumentImageContainers(
        &mut self,
        requirements: Vec<(image_resource::ImageId, image_resource::ContainerKey)>,
    ) -> io::Result<bool> {
        if requirements.is_empty() {
            return Ok(false);
        }
        let preferred_color_scheme = match self.state.settings.preferred_color_scheme.get() {
            PreferredColorScheme::kDark => 1,
            _ => 0,
        };
        let Some(main) = self.state.MainFrame().CurrentDocument() else {
            return Ok(false);
        };
        let resources = main.Resources().expect("main Document resources");
        let mut client = main.ResourceClient();
        let mut changed = false;
        for (resource_id, mut container) in requirements {
            if !container.preferred_color_scheme_is_explicit {
                container.preferred_color_scheme = preferred_color_scheme;
                container.preferred_color_scheme_is_explicit = true;
            }
            if DocumentImageVariantPublished(&resources, resource_id, &container) {
                continue;
            }
            changed |= resources.ConfigureDocumentImageContainer(
                resource_id,
                container,
                preferred_color_scheme,
                &mut client,
            )?;
        }
        // Deliver the catalog change to its LayoutObject clients before the
        // re-recording PrePaint reads their dirty bits, so the artifact
        // publishes the exact record its display items name.
        let rebound = ImagesChangedOnLayout(&main, &resources);
        Ok(changed || rebound)
    }
}

/// Whether the Document's catalog already holds the exact
/// SVGImageForContainer record of `container` for image `resource_id`.
fn DocumentImageVariantPublished(
    resources: &DocumentResourceFetcher,
    resource_id: image_resource::ImageId,
    container: &image_resource::ContainerKey,
) -> bool {
    resources
        .Images()
        .iter()
        .find(|image| image.id == resource_id)
        .is_some_and(|image| match &image.content {
            image_resource::PaintImageContent::Document(content) => {
                content.exact_record_for(container).is_some()
            }
            image_resource::PaintImageContent::Bitmap(_)
            | image_resource::PaintImageContent::Generated(_) => false,
        })
}

/// ImageResourceContent::NotifyObservers for the Document's catalog after
/// its container variants changed during Paint: the resident LayoutView
/// result paints with the new catalog in place and the clients whose entry
/// changed are invalidated for the re-recording PrePaint
/// (ImageResourceObserver::ImageChanged). Layout itself takes the catalog
/// (`LayoutMutation::ImagesChanged`) at the next rendering update, so a
/// variant that changes intrinsic geometry relays out then, not inside this
/// Paint. Returns whether the resources changed.
fn ImagesChangedOnLayout(main: &FrameDocument, resources: &DocumentResourceFetcher) -> bool {
    let images = resources.Images();
    let (previous, next) = {
        let layout = main.Layout().borrow();
        let Some(output) = layout.GetLayoutResult() else {
            return false;
        };
        let Some(previous) = output.DocumentResources().cloned() else {
            return false;
        };
        if Arc::ptr_eq(&previous.images, &images) {
            return false;
        }
        let mut next = PaintResources::clone(&previous);
        next.images = images;
        let next = Arc::new(next);
        if !output.SetDocumentResources(next.clone()) {
            return false;
        }
        (previous, next)
    };
    main.Layout()
        .borrow_mut()
        .Resources()
        .NotifyPaintResourcesChanged(&[previous], &next);
    true
}

impl super::lifecycle::PageLifecycle<'_> {
    /// Admit or prioritize image requests from current client geometry.
    /// ClientRects is evaluated after pending scroll offsets reach Layout, so
    /// this covers both programmatic and compositor-owned viewport scrolling
    /// without asking script to rediscover the same DOM state. CSS images are
    /// included with replaced images: a late mask/background in a long page
    /// must not remain behind earlier offscreen image transfers once its owner
    /// becomes visible. Each local frame's Document runs its own pass
    /// (LazyLoadImageObserver is per Document), in its frame's viewport.
    pub(super) fn StartVisibleDeferredImages(&self) -> io::Result<usize> {
        let mut admitted = 0;
        for frame in self.state.FrameTree().FramesInTreeOrder() {
            let Some(doc) = frame.CurrentDocument() else {
                continue;
            };
            admitted += frame.StartVisibleDeferredImages(&doc)?;
        }
        Ok(admitted)
    }
}

impl local_frame::LocalFrame {
    /// One frame's lazy-image admission against its LocalFrameView's
    /// layout viewport.
    fn StartVisibleDeferredImages(&self, doc: &FrameDocument) -> io::Result<usize> {
        let Some(resources) = doc.Resources() else {
            return Ok(0);
        };
        let size = doc.view.layout_size.get();
        resources.UpdateLazyLoadIntersections(
            doc.Layout(),
            (size.width, size.height),
            matches!(self.Loader().Query().Status(), LoaderStatus::Finished),
        )
    }
}
