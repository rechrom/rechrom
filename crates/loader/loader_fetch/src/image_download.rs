//! ImageDownloaderImpl::DownloadImage / DidFetchImage (modules/image_downloader/
//! image_downloader_impl.cc:38-54,181-230). The loader of the requesting frame
//! owns transport and decode. No request or decoder escapes with the ticket.
use crate::{decode::ImageDecodeJob, IResourceFetchEngine, ResourceLoadEventPolicy, ResourceLoader};
use image_resource::{ContainerKey, ImmutableImageBitmap};
use loader_network::{RequestDestination, URLRequest};
use std::{
    io,
    rc::{Rc, Weak},
    task::Poll,
};

/// A distinct client even when the underlying URL load is coalesced.
/// Dropping the last ticket withdraws only this client's interest.
#[derive(Clone, Debug)]
pub struct ImageDownloadId(Rc<()>);
impl PartialEq for ImageDownloadId {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ImageDownloadId {}

pub type ImageDownloadResult = Poll<Option<ImmutableImageBitmap>>;

#[derive(Default)]
pub struct ImageDownloads(Vec<Download>);

struct Download {
    client: Weak<()>,
    size: u32,
    state: State,
}

enum State {
    Fetch(ResourceLoader),
    Decode(ImageDecodeJob),
    Finished(Option<ImmutableImageBitmap>),
}

impl ImageDownloads {
    pub fn Start(
        &mut self,
        fetcher: &dyn IResourceFetchEngine,
        request: URLRequest,
        size: u32,
    ) -> io::Result<ImageDownloadId> {
        if size == 0 || request.destination != RequestDestination::kImage || request.fetch.is_none()
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected a frame image request and a nonzero size",
            ));
        }
        let id = ImageDownloadId(Rc::new(()));
        let resource = fetcher
            .StartWithLoadEventPolicy(request, ResourceLoadEventPolicy::ForceNonBlockingImage);
        let mut download = Download {
            client: Rc::downgrade(&id.0),
            size,
            state: State::Fetch(resource),
        };
        // A data URL or memory cache hit may already be complete. An
        // outstanding operation posts to the fetcher's normal loading runner.
        download.Advance(fetcher);
        self.0.push(download);
        Ok(id)
    }

    pub fn Advance(&mut self, fetcher: &dyn IResourceFetchEngine) {
        self.0.retain_mut(|download| {
            if download.client.strong_count() == 0 {
                return false;
            }
            download.Advance(fetcher);
            true
        });
    }

    pub fn Result(&self, id: &ImageDownloadId) -> ImageDownloadResult {
        let Some(download) = self
            .0
            .iter()
            .find(|d| d.client.as_ptr() == Rc::as_ptr(&id.0))
        else {
            // Stop, failure or document replacement retired this request.
            return Poll::Ready(None);
        };
        match &download.state {
            State::Finished(result) => Poll::Ready(result.clone()),
            _ => Poll::Pending,
        }
    }
}

impl Download {
    fn Advance(&mut self, engine: &dyn IResourceFetchEngine) {
        let fetcher = engine.Context();
        if let State::Fetch(resource) = &mut self.state {
            if !resource.Poll() {
                return;
            }
            let job = crate::RequireResponse(resource.TakeResult()).and_then(|response| {
                // MultiResolutionImageResourceFetcher::OnURLFetchComplete
                // (multi_resolution_image_resource_fetcher.cc:150-164).
                if response.status_code != 200 && !response.final_url.starts_with("data:") {
                    return Err(io::Error::other("image download failed"));
                }
                fetcher.BeginImageDecode(
                    fetcher.RetainEncodedImage(response.body),
                    &response.mime_type,
                    &ContainerKey::new(self.size, self.size, 1., 1.),
                )
            });
            self.state = match job {
                Ok(job) => State::Decode(job),
                Err(_) => State::Finished(None),
            };
        }
        if let State::Decode(job) = &mut self.state {
            if let Some(decoded) = job.poll() {
                self.state = State::Finished(decoded.ok().and_then(|image| {
                    let document = match &image {
                        crate::DecodedImageResource::Document { resource_id, .. } => {
                            Some(*resource_id)
                        }
                        _ => None,
                    };
                    let bitmap = fetcher.GetDecodeEngine().DownloadedBitmap(image, self.size, &fetcher.image_pixels);
                    if let Some(id) = document {
                        fetcher.ReleaseDocumentImage(id);
                    }
                    bitmap.ok()
                }));
            }
        }
    }
}
