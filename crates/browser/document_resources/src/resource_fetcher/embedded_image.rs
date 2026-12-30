//! Static bitmap publication for an embedding document. Sources are local
//! resource slots chosen by its owner, independent of web image downloads.
use super::*;

impl DocumentResourceFetcher {
    // ImageResourceContent::UpdateImage (image_resource_content.cc:485-603).
    // A browser-supplied bitmap is a still image. Reuse the receiving
    // document's slot on replacement, with new PaintImage pixels and revision.
    pub fn SetEmbeddedImage(
        &self,
        loader: &dyn loader::IFrameLoaderEngine,
        source: &str,
        bitmap: &image_resource::ImmutableImageBitmap,
        client: &mut dyn DocumentResourceFetcherClient,
    ) -> io::Result<()> {
        use image_resource::{
            PaintImageAnimationInfo, PaintImageAnimationMetadata, PaintImageCompletionState,
            PaintImageId, PaintImageMetadata,
        };
        let previous = self
            .document
            .borrow()
            .GetDocument()
            .ImageResourceFor(source)
            .copied();
        let mut image = PaintImage {
            width: bitmap.width,
            height: bitmap.height,
            paint_image_id: PaintImageId::allocate(),
            content: PaintImageContent::Bitmap(bitmap.rgba8.clone()),
            compositor_metadata: Ok(PaintImageMetadata {
                animation: PaintImageAnimationMetadata::Known(
                    PaintImageAnimationInfo::confirmed_static(),
                ),
                completion_state: PaintImageCompletionState::Done,
                is_multipart: false,
            }),
            is_cors_same_origin: true,
            ..Default::default()
        };
        let Some(mut metadata) = previous else {
            image.id = loader.RegisterEmbeddedImage()?;
            self.AddInitialImage(source.to_owned(), image, client);
            return Ok(());
        };
        let mut owner = self.document.borrow_mut();
        let content = owner
            .GetDocument()
            .ImageResourceContentFor(source)
            .ok_or_else(|| io::Error::other("missing embedded image content"))?;
        let mut images = self.images.borrow_mut();
        let slot = Arc::make_mut(&mut images)
            .iter_mut()
            .find(|p| p.id == metadata.id)
            .ok_or_else(|| io::Error::other("missing embedded image"))?;
        if slot
            .BitmapPixels()
            .is_some_and(|p| Arc::ptr_eq(p, &bitmap.rgba8))
        {
            return Ok(());
        }
        image.id = slot.id;
        image.revision = slot.revision + 1;
        metadata.natural_width = f64::from(bitmap.width);
        metadata.natural_height = f64::from(bitmap.height);
        metadata.known_to_be_opaque = bitmap.rgba8.chunks_exact(4).all(|p| p[3] == 255);
        *slot = image;
        content.SetImageSnapshot(Arc::new(slot.clone()));
        owner.GetDocumentMut().SetImageResourceWithContent(
            source.to_owned(),
            metadata,
            Some(content),
        );
        drop(images);
        drop(owner);
        client.Host().InvalidateLifecycle(
            LifecycleInvalidation::STYLE
                | LifecycleInvalidation::LAYOUT
                | LifecycleInvalidation::PAINT_RESOURCES,
        );
        Ok(())
    }
}
