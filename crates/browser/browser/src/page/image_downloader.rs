//! WebContents::DownloadImage -> ImageDownloaderImpl. Downloads live on the
//! requesting Page's document sequence. Only a detached bitmap crosses it.
use super::*;
pub use document_resources::IconURL;
use image_resource::ImmutableImageBitmap;
use std::task::Poll;

/// Only the requesting client's ticket and desired output size cross the
/// loader boundary. Downloads never retain a FrameLoader or a Document.
pub struct ImageDownload {
    id: loader::ImageDownloadId,
    size: u32,
}

impl Page {
    // LocalFrame::UpdateFaviconURL (local_frame.cc:3576-3606). The main
    // document's version changes on link insertion, removal and attribute edits.
    pub fn IconURLVersion(&self) -> Option<(u128, u64)> {
        let owner = self.Document();
        let doc = owner.GetDocument();
        doc.LoadEventFinished()
            .then(|| (doc.RootHandle().Identity(), doc.DomTreeVersion()))
    }

    pub fn IconURLs(&self) -> Vec<IconURL> {
        self.MainDocument()
            .Resources()
            .map_or_else(Vec::new, |r| r.IconURLs())
    }

    pub fn DownloadImage(&self, url: &url::Url, size: u32) -> Option<ImageDownload> {
        let request = self.MainDocument().Resources()?.PrepareImageDownload(url)?;
        let id = self
            .state
            .MainFrameLoader()
            .DownloadImage(request, size)
            .ok()?;
        Some(ImageDownload { id, size })
    }

    pub fn ImageDownloadResult(
        &self,
        download: &ImageDownload,
    ) -> Poll<Option<ImmutableImageBitmap>> {
        let result = self
            .state
            .MainFrameLoader()
            .Query()
            .ImageDownloadResult(&download.id);
        result.map(|bitmap| {
            bitmap.and_then(|bitmap| {
                crate::image_bitmap_service::RasterImageBitmapService::FitToSize(
                    bitmap,
                    download.size,
                )
                .ok()
            })
        })
    }

    /// The embedding document gets its own resource identity. It never
    /// resolves a URL supplied by another Page or shares that Page's decoder.
    pub(super) fn SetEmbeddedImage(
        &mut self,
        source: &str,
        bitmap: &ImmutableImageBitmap,
    ) -> io::Result<()> {
        let main = self.MainDocument();
        let resources = main
            .Resources()
            .ok_or_else(|| io::Error::other("missing document resources"))?;
        resources.SetEmbeddedImage(
            self.state.MainFrameLoader().as_ref(),
            source,
            bitmap,
            &mut main.ResourceClient(),
        )?;
        self.FinishInputTask()
    }
}
