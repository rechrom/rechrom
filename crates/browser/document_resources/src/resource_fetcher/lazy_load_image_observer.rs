// Copyright The Chromium Authors. BSD-style license; see Chromium LICENSE.
//! Image targets of Blink's LazyLoadMediaObserver, core/html/media/
//! lazy_load_media_observer.cc:40-64,97-140 at 6c1d401f.
use super::*;
use intersection_observer::{
    IntersectionObserver, IntersectionObserverDelegate, IntersectionObserverEntry,
    IntersectionObserverParams, IntersectionObserverTarget, MINIMUM_THRESHOLD,
};
use std::{cell::OnceCell, rc::Weak};
use weborigin::network_connection_type::WebEffectiveConnectionType;

// LazyLoadMediaObserver::GetLazyLoadingMarginPx (cc:152-176) and
// core/frame/settings.json5:1101-1129. The native observer normalizes
// the two fixed lengths to four sides and applies them to scrollports.
fn IntersectionParams(connection: WebEffectiveConnectionType) -> IntersectionObserverParams {
    use WebEffectiveConnectionType as E;
    let margin = match connection {
        E::Unknown => 3000,
        E::Offline | E::Slow2G => 8000,
        E::Type2G => 6000,
        E::Type3G => 2500,
        E::Type4G => 1250,
    };
    IntersectionObserverParams {
        scroll_margin: vec![
            foundation::Length::Fixed(margin),
            foundation::Length::Fixed(margin / 2),
        ],
        thresholds: vec![MINIMUM_THRESHOLD],
        ..Default::default()
    }
}

type ResolveTarget = dyn Fn(dom::Node) -> Option<Rc<dyn IntersectionObserverTarget>>;

struct ImageObserverClient {
    fetcher: Weak<DocumentResourceFetcher>,
    connection: WebEffectiveConnectionType,
    document_root: Option<dom::Node>,
    target: Rc<ResolveTarget>,
}

/// Each Document retains one observer. The actual observations, cached
/// geometry and threshold history live on the canonical Element targets.
#[derive(Default)]
pub struct LazyLoadImageObserver {
    client: OnceCell<ImageObserverClient>,
    observer: OnceCell<Rc<IntersectionObserver>>,
}

impl DocumentResourceFetcher {
    pub fn LazyLoadImageObserver(&self) -> &LazyLoadImageObserver {
        &self.html_images.lazy_load_observer
    }

    /// Supply only the owning frame's canonical target resolver. No
    /// controller or observation is allocated until an image is deferred.
    pub fn BindLazyImageObserver(
        self: &Rc<Self>,
        connection: WebEffectiveConnectionType,
        document_root: Option<dom::Node>,
        target: Rc<ResolveTarget>,
    ) {
        let client = ImageObserverClient {
            fetcher: Rc::downgrade(self),
            connection,
            document_root,
            target,
        };
        assert!(self.LazyLoadImageObserver().client.set(client).is_ok());
    }
}

impl LazyLoadImageObserver {
    pub fn StartMonitoringNearViewport(&self, node_id: u64) {
        let Some(client) = self.client.get() else {
            return;
        };
        let Some(fetcher) = client.fetcher.upgrade() else {
            return;
        };
        let element = {
            let owner = fetcher.document.borrow();
            let doc = owner.GetDocument();
            let Some(index) = doc.FindNodeById(node_id) else {
                return;
            };
            doc.NodeHandle(index)
        };
        let Some(target) = (client.target)(element) else {
            return;
        };
        if self.observer.get().is_none() {
            let Some(controller) = target.Controller() else {
                return;
            };
            let root = match client.document_root {
                Some(node) => {
                    let Some(root) = (client.target)(node) else {
                        return;
                    };
                    Some(root)
                }
                None => None,
            };
            let observer = IntersectionObserver::Create(
                controller.Environment(),
                Rc::new(LoadIfNearViewport(client.fetcher.clone())),
                root,
                IntersectionParams(client.connection),
            )
            .expect("fixed lazy image observer parameters");
            assert!(self.observer.set(observer).is_ok());
        }
        self.observer.get().unwrap().Observe(target);
    }

    pub fn StopMonitoring(&self, node_id: u64) {
        let Some(observer) = self.observer.get() else {
            return;
        };
        let Some(fetcher) = self.client.get().and_then(|c| c.fetcher.upgrade()) else {
            return;
        };
        let target = {
            let owner = fetcher.document.borrow();
            let doc = owner.GetDocument();
            doc.FindNodeById(node_id)
                .and_then(|index| doc.IntersectionObserverTarget(index))
        };
        if let Some(target) = target {
            observer.Unobserve(&*target);
        }
    }

    pub fn IsMonitoring(&self, node_id: u64) -> bool {
        self.observer.get().is_some_and(|observer| {
            observer.Observations().iter().any(|observation| {
                observation
                    .Target()
                    .is_some_and(|target| target.NodeId() == node_id)
            })
        })
    }
}

struct LoadIfNearViewport(Weak<DocumentResourceFetcher>);

impl IntersectionObserverDelegate for LoadIfNearViewport {
    fn Deliver(&self, entries: &[IntersectionObserverEntry], _: &Rc<IntersectionObserver>) {
        let Some(fetcher) = self.0.upgrade() else {
            return;
        };
        for entry in entries {
            // Only explicitly lazy images enter this observer. Wait for
            // intersection even when their computed style is invisible.
            if !entry.geometry.IsIntersecting() {
                continue;
            }
            // HTMLImageElement::LoadDeferredImageFromMicrotask. Commit the
            // loader's FullImage state before posting its generation-bound
            // update. No network call can fail on this asynchronous branch.
            fetcher
                .ResumeDeferredHTMLImage(entry.target.NodeId(), false, true)
                .expect("asynchronous image resumption");
        }
    }
}
