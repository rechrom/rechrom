//! Own each admitted TextTrackResource until a terminal turn or cancellation.
use crate::{ResourceFetcher, TextTrackResource, TextTrackResourceClient};
use loader_network_base::URLRequest;
use std::rc::{Rc, Weak};

impl ResourceFetcher {
    pub fn FetchTextTrack(
        &self,
        request: URLRequest,
        client: Weak<dyn TextTrackResourceClient>,
    ) -> Rc<TextTrackResource> {
        let _request = crate::fetcher_lifecycle::RequestResourceScope::new(
            self.is_in_request_resource.clone(),
        );
        let resource = TextTrackResource::Start(self.context(), request, client);
        self.text_track_resources
            .borrow_mut()
            .insert(resource.Identity(), resource.clone());
        self.context().RequestWake();
        resource
    }
    pub(crate) fn PollTextTrackResources(&self) -> usize {
        let resources = self
            .text_track_resources
            .borrow()
            .values()
            .cloned()
            .collect::<Vec<_>>();
        let mut completed = 0;
        for resource in resources {
            let (finished, progress) = resource.Poll();
            if finished {
                self.text_track_resources
                    .borrow_mut()
                    .remove(&resource.Identity());
                completed += 1;
                if let Some(observer) = self.context().RawResourceObserver() {
                    observer.DidFinishLoading(resource.Identity(), resource.Status());
                }
            } else if progress {
                // A bounded stream may already contain its next record. Keep
                // the existing resource wake/turn owner responsible for it.
                self.context().RequestWake();
            }
        }
        completed
    }
    pub(crate) fn CancelTextTrackResources(&self) {
        let resources = std::mem::take(&mut *self.text_track_resources.borrow_mut());
        for resource in resources.into_values() {
            resource.Cancel();
        }
    }
}
