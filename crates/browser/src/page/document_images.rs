//! Responsive image sizes and document-image containers.
use super::*;

/// Responsive auto sizes and document-image containers.
impl Page {
    /// Publish HTMLImageElement's rendered auto-sizes width and run the same
    /// source reselection that ResizeObserver::OnResize triggers in Blink.
    /// The content-box width is unzoomed and rounded before it becomes the
    /// retained `last auto-sizes width`.
    pub(super) fn ReconcileResponsiveAutoSizes(&mut self) -> io::Result<()> {
        let mut trace = browser_tracing::span("lifecycle", "Page.ReconcileResponsiveAutoSizes");
        // ResizeObserverController::GatherObservations visits observer
        // targets only. Without a lazy-loaded auto-sized <img> target
        // (Document::ObserveForLazyLoadedAutoSizedImg) Blink has no such
        // observer, so no fragment walk runs.
        if !self
            .state
            .MainDocument().document
            .borrow()
            .GetDocument()
            .HasLazyLoadedAutoSizedImages()
        {
            trace.set("iterations", 0.0);
            trace.set("responsive_images", 0.0);
            return Ok(());
        }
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
                let current_main = self.state.MainDocument();
                let owner = current_main.document.borrow();
                let _document_lease = layout::lifecycle::DocumentLease::new(owner.GetDocument());
                let current_main = self.state.MainDocument();
                let layout = current_main.layout.borrow();
                let output = layout
                    .GetLayoutResult()
                    .expect("responsive auto-size layout has fragments");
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
                let current_main = self.state.MainDocument();
                let mut owner = current_main.document.borrow_mut();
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
                self.state.MainDocument().Resources().expect("main Document resources").QueueReferencedImages()?
            };
            if !selection_changed {
                break;
            }
            let _trace = browser_tracing::span("lifecycle", "Page.RelayoutResponsiveImages");
            // The main frame's Document::UpdateStyleAndLayout step.
            let main_frame = self.state.FrameTree().main_frame.clone();
            self.state
                .UpdateFrameStyleAndLayout(&main_frame, &self.state.MainDocument(), LayoutUpdateKind::Paint);
        }
        trace.set("iterations", iterations as f64);
        trace.set("responsive_images", responsive_images as f64);
        Ok(())
    }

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
        let preferred_color_scheme = match self.state.preferred_color_scheme.get() {
            PreferredColorScheme::kDark => 1,
            _ => 0,
        };
        let requirements = {
            let constraints = self.state.constraints.borrow();
            let mut requirements = BTreeMap::new();
            // Only document (SVG) images have per-container variants
            // (SVGImageForContainer); without one the walk finds nothing.
            if constraints.images.iter().any(|image| image.IsDocumentImage()) {
                let lease_main = self.state.MainDocument();
                let _document_lease = LeaseLayoutDocument(&lease_main.document);
                let current_main = self.state.MainDocument();
                let layout = current_main.layout.borrow();
                let output = layout
                    .GetLayoutResult()
                    .expect("document image containers need the resident layout result");
                collect(
                    output.PaintCursor(),
                    &constraints.images,
                    constraints.device_pixel_ratio,
                    preferred_color_scheme,
                    &mut requirements,
                );
            }
            requirements
        };
        let resources = self.state.MainDocument().Resources().expect("main Document resources").clone();
        let state = self.state.clone();
        let mut client = self.state.MainDocument().ResourceClient();
        for (resource_id, requirements) in requirements {
            for container in requirements {
                let already_published = self
                    .state
                    .constraints
                    .borrow()
                    .images
                    .iter()
                    .find(|image| image.id == resource_id)
                    .is_some_and(|image| match &image.content {
                        image_resource::PaintImageContent::Document(content) => {
                            content.exact_record_for(&container).is_some()
                        }
                        image_resource::PaintImageContent::Bitmap(_) => false,
                    });
                if already_published {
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
        // Paint-only fragment data can retain an earlier resource catalog.
        // Rebind the current immutable catalog even when every container was
        // already published (or there are only background-image clients).
        // Otherwise a resize back to a retained variant or a host preference
        // change would record against stale resources despite exact fulfillment.
        {
            let constraints = self.state.constraints.borrow();
            let resources = Arc::new(PaintResources {
                fonts: constraints.fonts.clone(),
                images: constraints.images.clone(),
                canvases: constraints.canvases.clone(),
                device_pixel_ratio: constraints.device_pixel_ratio,
                preferred_color_scheme: constraints.preferred_color_scheme,
                layout_zoom_factor: constraints.layout_zoom_factor,
                base_background_color: self.state.base_background_color.get(),
                paints_opaque_base_background: self.state.should_paint_base_background_color.get(),
                should_clear_document_background: self.state.should_clear_document_background.get(),
                viewport: constraints.viewport,
            });
            let mut trace = browser_tracing::span("resource", "Page.BindPaintResources");
            // The document's catalog is held once by the Layout result, as
            // ImageResourceContent/Font retain their identity when current.
            let (previous, rebound) = {
                let current_main = self.state.MainDocument();
                let layout = current_main.layout.borrow();
                let output = layout
                    .GetLayoutResult()
                    .expect("paint resources bind to the resident layout result");
                let previous = output.DocumentResources().cloned();
                (previous, output.SetDocumentResources(resources.clone()))
            };
            trace.set("rebound", rebound as u8 as f64);
            drop(constraints);
            // ImageResourceObserver::ImageChanged and the frame-view resource
            // notifications reach their LayoutObjects, which the next
            // PrePaint reads at each visit.
            if let Some(previous) = previous.filter(|_| rebound) {
                let clients = self
                    .state
                    .MainDocument().layout
                    .borrow_mut()
                    .Resources()
                    .NotifyPaintResourcesChanged(&[previous], &resources);
                trace.set("invalidated_clients", clients as f64);
            }
            return Ok(rebound);
        }
    }

    pub(super) fn ConfigurePaintDocumentImageContainers(
        &mut self,
        requirements: Vec<(image_resource::ImageId, image_resource::ContainerKey)>,
    ) -> io::Result<bool> {
        if requirements.is_empty() {
            return Ok(false);
        }
        let preferred_color_scheme = match self.state.preferred_color_scheme.get() {
            PreferredColorScheme::kDark => 1,
            _ => 0,
        };
        let resources = self.state.MainDocument().Resources().expect("main Document resources").clone();
        let state = self.state.clone();
        let mut client = self.state.MainDocument().ResourceClient();
        let mut changed = false;
        for (resource_id, mut container) in requirements {
            if !container.preferred_color_scheme_is_explicit {
                container.preferred_color_scheme = preferred_color_scheme;
                container.preferred_color_scheme_is_explicit = true;
            }
            let already_published = self
                .state
                .constraints
                .borrow()
                .images
                .iter()
                .find(|image| image.id == resource_id)
                .is_some_and(|image| match &image.content {
                    image_resource::PaintImageContent::Document(content) => {
                        content.exact_record_for(&container).is_some()
                    }
                    image_resource::PaintImageContent::Bitmap(_) => false,
                });
            if already_published {
                continue;
            }
            changed |= resources.ConfigureDocumentImageContainer(
                resource_id,
                container,
                preferred_color_scheme,
                &mut client,
            )?;
        }
        let constraints = self.state.constraints.borrow();
        let resources = Arc::new(PaintResources {
            fonts: constraints.fonts.clone(),
            images: constraints.images.clone(),
            canvases: constraints.canvases.clone(),
            device_pixel_ratio: constraints.device_pixel_ratio,
            preferred_color_scheme: constraints.preferred_color_scheme,
            layout_zoom_factor: constraints.layout_zoom_factor,
            base_background_color: self.state.base_background_color.get(),
            paints_opaque_base_background: self.state.should_paint_base_background_color.get(),
            should_clear_document_background: self.state.should_clear_document_background.get(),
            viewport: constraints.viewport,
        });
        // Retained fragment-local Paint data can still point at the catalog
        // from before an earlier container mutation. Even when the requested
        // variant is already present in Page's current catalog, bind that
        // catalog and re-record once so the immutable artifact publishes the
        // exact record named by its display items.
        let (previous, rebound) = {
            let current_main = self.state.MainDocument();
            let layout = current_main.layout.borrow();
            let output = layout
                .GetLayoutResult()
                .expect("paint resources bind to the resident layout result");
            let previous = output.DocumentResources().cloned();
            (previous, output.SetDocumentResources(resources.clone()))
        };
        drop(constraints);
        // Deliver the catalog change to its LayoutObject clients before the
        // re-recording PrePaint reads their dirty bits.
        if let Some(previous) = previous.filter(|_| rebound) {
            self.state
                .MainDocument().layout
                .borrow_mut()
                .Resources()
                .NotifyPaintResourcesChanged(&[previous], &resources);
        }
        Ok(changed || rebound)
    }

}
