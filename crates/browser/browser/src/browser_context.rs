//! Shared embedding dependencies for one browser profile.
//! Chromium's BrowserContext supplies the network context of a storage
//! partition (content/public/browser/web_contents.h:155-178). In this
//! single-process embedding, hosts can also share font services and finite
//! worker pools. Each Page creates its own loader, script runtime and worker
//! wake bindings. Session storage stays with the WebContents.

use crate::page::{Page, PageClient, ScriptEnvironment, WorkerThreadHost};
use javascript::javascript_runtime::JavaScriptRuntime;
use std::{cell::RefCell, io, rc::Rc, sync::Arc};

/// Supply this once at assembly time. Window handles, frame clocks and
/// presentation surfaces are local to each embedding.
#[derive(Default)]
pub struct BrowserContext {
    pub features: crate::WebFeatures,
    /// None keeps the engine's Unicode and Date support without ECMA-402.
    pub intl: Option<Arc<crate::IntlProvider>>,
    /// Execution provider for the guest WebAssembly API, shared by all agents.
    pub wasm: Option<crate::Wasm>,
    /// Shared with each Window and Worker. None keeps secure random values.
    pub crypto: Option<Arc<dyn crate::CryptoProvider>>,
    pub network: loader::network::DefaultURLLoaderOptions,
    pub platform: platform::PlatformServices,
    pub threads: crate::page::PageThreads,
}

/// Bind these on the document sequence. Workers wake the document that
/// created them, even when several Pages share a profile.
pub struct PageScripting {
    pub runtime: Box<dyn JavaScriptRuntime>,
    pub workers: Option<Arc<dyn WorkerThreadHost>>,
}

impl BrowserContext {
    /// The widget uses integer dimensions while the initial containing
    /// block can have a fractional size in CSS pixels.
    pub fn page_environment(&self, size: layout::values::Size) -> crate::PageHostEnvironment {
        let mut host = crate::page_environment(
            size.width.ceil() as u32,
            size.height.ceil() as u32,
            &self.platform,
            self.intl.as_deref(),
        );
        host.layout_size = size;
        host.web_api = self.features.web_api.clone();
        host.web_api.crypto = self.crypto.clone();
        host
    }

    /// Assemble the standard browser services on the Page's owning sequence.
    /// The embedder supplies its view settings, client and optional script
    /// runtime. Page::CreateWithThreads remains available for custom loaders
    /// and decoders. Both paths use the same engine graph.
    pub fn create_page(
        &self,
        host: crate::PageHostEnvironment,
        client: Option<Rc<RefCell<dyn PageClient>>>,
        scripting: Option<PageScripting>,
    ) -> io::Result<Page> {
        let loader = loader::network::DefaultURLLoader::new(self.network.clone())?;
        let document_images =
            crate::CreateSVGImageDecoderWithEnvironment(&crate::CreateLayoutRegistry(), &host);
        let mut threads = self.threads.clone();
        let environment = if let Some(scripting) = scripting {
            threads.workers = scripting.workers;
            Some(ScriptEnvironment {
                runtime: scripting.runtime,
                xhr: loader::fetch::xhr_transport::CreateHTTPXMLHttpRequestTransport(
                    &self.network,
                )?,
                user_agent_metadata: self.network.user_agent_metadata.clone().unwrap_or_default(),
                user_agent: self.network.user_agent.clone(),
            })
        } else {
            None
        };
        Ok(Page::CreateWithThreads(
            Rc::new(RefCell::new(loader)),
            Rc::new(RefCell::new(
                image_decoders::skia_image_decoder::SkiaImageDecoder,
            )),
            Rc::new(RefCell::new(document_images)),
            host,
            environment,
            client,
            threads,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_pages_share_services_and_keep_separate_documents() {
        crate::test_thread::run(|| {
            let context = BrowserContext::default();
            let open = |title: &str| {
                let mut page = Page::new(crate::PageConfig::standalone(&context, 320.5, 240.0)).unwrap();
                page.Navigate(&format!("data:text/html,%3Ctitle%3E{title}%3C/title%3E")).unwrap();
                let limit = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while page.IsLoading() {
                    assert!(
                        std::time::Instant::now() < limit,
                        "data URL did not finish loading"
                    );
                    page.RunFor(std::time::Duration::from_millis(1)).unwrap();
                }
                page
            };
            let mut first = open("First");
            assert!(first.Evaluate("if (document.title !== 'First') throw Error('wrong document');", "standalone").unwrap().Succeeded());
            let second = open("Second");
            assert_eq!(first.Title(), "First");
            assert_eq!(second.Title(), "Second");
        });
    }

    #[test]
    fn contexts_supply_separate_devices_and_per_owner_font_providers() {
        crate::test_thread::run(|| {
            use std::sync::atomic::{AtomicUsize, Ordering};
            let make = |max_touch_points: i32| {
                let mut platform = platform::PlatformServices::default();
                let count = Arc::new(AtomicUsize::new(0));
                let calls = count.clone();
                let create = platform.fonts.create_provider.clone();
                platform.fonts.create_provider = Arc::new(move || {
                    calls.fetch_add(1, Ordering::Relaxed);
                    create()
                });
                platform.pointer_devices = Arc::new(move || {
                    use platform::pointer_device::*;
                    PointerDevices {
                        pointer_types: POINTER_TYPE_COARSE,
                        hover_types: HOVER_TYPE_NONE,
                        primary_pointer: POINTER_TYPE_COARSE,
                        primary_hover: HOVER_TYPE_NONE,
                        max_touch_points,
                    }
                });
                (
                    BrowserContext {
                        features: Default::default(),
                        platform,
                        intl: Default::default(),
                        wasm: None,
                        crypto: None,
                        network: Default::default(),
                        threads: Default::default(),
                    },
                    count,
                )
            };
            let (first, first_count) = make(2);
            let (second, second_count) = make(5);
            let size = layout::values::Size {
                width: 320.,
                height: 240.,
            };
            let host = first.page_environment(size);
            assert_eq!(host.pointer_device.max_touch_points, 2);
            assert_eq!(
                second
                    .page_environment(size)
                    .pointer_device
                    .max_touch_points,
                5
            );
            assert!(Arc::ptr_eq(&host.media.audio, &first.platform.media.audio));
            assert!(!Arc::ptr_eq(
                &host.media.audio,
                &second.platform.media.audio
            ));
            let _page = first.create_page(host, None, None).unwrap();
            assert_eq!(first_count.load(Ordering::Relaxed), 1);
            let _canvas = crate::page::CreateWorkerCanvasServicesWithFonts(&first.platform.fonts);
            assert_eq!(first_count.load(Ordering::Relaxed), 2);
            assert_eq!(second_count.load(Ordering::Relaxed), 0);
        });
    }
}
