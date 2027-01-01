//! Shared embedding dependencies for one browser profile.
//! Chromium's BrowserContext supplies the network context of a storage
//! partition (content/public/browser/web_contents.h:155-178). In this
//! single-process embedding, hosts can also share font services and finite
//! worker pools. Each Page creates its own loader, script runtime and worker
//! wake bindings. Session storage stays with the WebContents.

mod network;
pub use network::{ResourceObserver,ResourceRequest,ResourceHead};

use crate::page::{Page, PageClient, ScriptEnvironment, Scripted, WindowBindings, WorkerThreadHost};
use javascript::javascript_runtime::JavaScriptRuntime;
use std::{cell::RefCell, io, rc::Rc, sync::Arc, time::Instant};

/// The injected tree and optional enclosing heap. Platform observations
/// remain separate from requested bytes.
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryReport {
    pub heap: Option<crate::MemoryStats>,
    /// The host total includes heap. Only other_bytes is outside the tree.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub captured_heap: Option<memory_allocator::CapturedHeap>,
    pub platform: platform::memory::MemoryInfo,
}

impl MemoryReport {
    pub fn sample(
        scope: &crate::MemoryAllocator,
        provider: &platform::memory::MemoryProvider,
    ) -> Self {
        let (heap, captured_heap) = scope.stats_with_capture();
        Self { heap, captured_heap, platform: provider() }
    }
}

/// Supply this once at assembly time. Window handles, frame clocks and
/// presentation surfaces are local to each embedding.
pub struct BrowserContext {
    pub memory_allocator: crate::MemoryAllocator,
    /// One reclaimable pool for all Pages and frame sinks in this context.
    pub discardable_memory: Option<crate::DiscardableMemoryAllocator>,
    /// Shared across this profile's Pages. None uses the standalone cache.
    pub code_cache: Option<Arc<crate::page::GeneratedCodeCache>>,
    /// Runtime factory for document agents and their dedicated workers.
    pub script: Option<Arc<dyn crate::ScriptRuntimeProvider>>,
    pub features: crate::WebFeatures,
    /// None keeps the engine's Unicode and Date support without ECMA-402.
    pub intl: Option<Arc<crate::IntlProvider>>,
    /// Execution provider for the guest WebAssembly API, shared by all agents.
    pub wasm: Option<crate::Wasm>,
    /// Shared with each Window and Worker. None keeps secure random values.
    pub crypto: Option<Arc<dyn crate::CryptoProvider>>,
    /// Optional HTML media playback and file decoding for Web Audio.
    pub media: Option<Arc<dyn crate::MediaProvider>>,
    /// One factory per profile. Each document or worker owns its local codecs.
    pub images: Option<Arc<dyn crate::ImageProvider>>,
    pub network: loader::network::DefaultURLLoaderOptions,
    pub options: platform::ContextOptions,
    pub threads: crate::page::PageThreads,
}

impl Default for BrowserContext {
    fn default() -> Self {
        Self::with_script_provider(Some(Arc::new(crate::QuickJsProvider)))
    }
}

impl BrowserContext {
    /// Select the runtime at profile construction. A preview-only embedder
    /// can pass None without referencing the default QuickJS factory.
    pub fn with_script_provider(script: Option<Arc<dyn crate::ScriptRuntimeProvider>>) -> Self {
        Self::new(script, Default::default())
    }

    /// Bind the embedding's services without first constructing a default context.
    pub fn new(
        script: Option<Arc<dyn crate::ScriptRuntimeProvider>>,
        options: platform::ContextOptions,
    ) -> Self {
        Self {
            memory_allocator: Default::default(),
            discardable_memory: None,
            code_cache: None,
            script,
            features: Default::default(),
            intl: None,
            wasm: None,
            crypto: None,
            media: None,
            images: None,
            network: Default::default(),
            options,
            threads: Default::default(),
        }
    }
}

/// Bind these on the document sequence. Workers wake the document that
/// created them, even when several Pages share a profile.
pub struct PageScripting {
    pub runtime: Box<dyn JavaScriptRuntime>,
    pub workers: Option<Arc<dyn WorkerThreadHost>>,
}

impl BrowserContext {
    /// All windows in this profile wake for the same pool deadline, even
    /// with idle tabs. Sample the platform only when maintenance is due.
    pub fn maintain_discardable_memory(&self, now: Instant) -> Option<Instant> {
        self.discardable_memory
            .as_ref()?
            .maintain_if_due(now, || (self.options.memory)().pressure)
    }

    /// Each document sequence owns the layout heap, user agent style sheets
    /// and any thread-local state requested by its selected script provider.
    pub fn document_thread_initializer(&self) -> platform::ThreadInitializer {
        let platform_init = self.options.presentation_thread.clone();
        let layout_heap = self.memory_allocator.child("LayoutHeap");
        let user_agent = self.memory_allocator.child("UserAgentStyleSheets");
        let owner = self.memory_allocator.clone();
        let script = self.script.clone();
        Arc::new(move || {
            if layout_heap.is_enabled() {
                foundation::InitializeLayoutHeap(layout_heap.clone());
                crate::InitializeUserAgentStyleSheets(user_agent.clone());
            }
            if let Some(provider) = &script {
                provider.initialize_thread(&owner);
            }
            platform_init();
        })
    }

    pub fn memory_report(&self) -> MemoryReport {
        MemoryReport::sample(&self.memory_allocator, &self.options.memory)
    }

    /// The widget uses integer dimensions while the initial containing
    /// block can have a fractional size in CSS pixels.
    pub fn page_environment(&self, size: layout::values::Size) -> crate::PageHostEnvironment {
        self.page_environment_in(size, self.memory_allocator.child("Page"))
    }

    pub(crate) fn page_environment_in(
        &self,
        size: layout::values::Size,
        allocator: crate::MemoryAllocator,
    ) -> crate::PageHostEnvironment {
        let mut host = crate::page_environment(
            size.width.ceil() as u32,
            size.height.ceil() as u32,
            &self.options,
            self.intl.as_deref(),
            self.discardable_memory.clone(),
        );
        host.memory_allocator = allocator;
        host.code_cache = self.code_cache.clone();
        host.layout_size = size;
        host.web_api = self.features.web_api.clone();
        host.web_api.crypto = self.crypto.clone();
        host.web_api.images = self.images.clone();
        host.set_media_provider(self.media.clone());
        host
    }

    /// Assemble the standard browser services on the Page's owning sequence.
    /// The embedder supplies its view settings, client and optional script
    /// runtime. Page::CreateWithThreads remains available for custom loaders
    /// and decoders. Both paths use the same engine graph.
    #[inline]
    pub fn create_page(
        &self,
        host: crate::PageHostEnvironment,
        client: Option<Rc<RefCell<dyn PageClient>>>,
        scripting: Option<PageScripting>,
    ) -> io::Result<Page> {
        let scripting = scripting.map(|runtime| (runtime, &WindowBindings::SCRIPTED));
        let rendering = crate::PageRendering::default_in(
            &host.memory_allocator,
            host.font_services.render,
            Some(crate::InteractionModule::default()),
        );
        self.assemble_page(host, client, scripting, rendering)
    }

    pub(crate) fn assemble_page(
        &self,
        host: crate::PageHostEnvironment,
        client: Option<Rc<RefCell<dyn PageClient>>>,
        scripting: Option<Scripted<PageScripting>>,
        mut rendering: crate::PageRendering,
    ) -> io::Result<Page> {
        let fonts = &host.environment.font_components;
        if rendering.initial.layout.is_some() && (fonts.typefaces.is_none() || fonts.shaping.is_none()) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "layout requires both typeface and shaping engines",
            ));
        }
        // The transport and the document must advertise the same codec.
        // Only ask the platform for a decoder if this slot is still open.
        let selected_types = rendering.loader.bitmap_types();
        let images = match (selected_types, &rendering.initial.layout) {
            (None, Some(_)) => host.web_api.images.as_ref().and_then(|p| p.create_decoder()),
            _ => None,
        };
        let observer = client.as_ref().and_then(|client| client.borrow().ResourceObserver());
        let loader = match rendering.loader.transport() {
            Some(loader) => loader,
            None => self.default_page_loader(
                selected_types.unwrap_or_else(|| {
                    images.as_ref().map_or(&[], |d| d.borrow().SupportedTypes())
                }),
                observer.clone(),
            )?,
        };
        let document_images = rendering.paint.as_ref().and_then(|paint| {
            paint.document_images(&host, rendering.initial.animation.borrow().as_ref())
        });
        let mut threads = self.threads.clone();
        let environment = if let Some((scripting, bindings)) = scripting {
            threads.workers = scripting.workers;
            let environment = ScriptEnvironment {
                runtime: scripting.runtime,
                xhr: match rendering.loader.take_xhr() {
                    Some(xhr) => xhr,
                    None => loader::fetch::xhr_transport::CreateObservedHTTPTransport(
                        &self.network,
                        Some(network::script_observer(observer)),
                    )?,
                },
                user_agent_metadata: self.network.user_agent_metadata.clone().unwrap_or_default(),
                user_agent: self.network.user_agent.clone(),
            };
            Some((environment, bindings))
        } else {
            None
        };
        Page::Assemble(
            loader,
            images,
            document_images,
            host,
            environment,
            client,
            threads,
            rendering,
        )
    }

    pub(crate) fn default_page_loader(
        &self,
        image_types: &[&str],
        observer: Option<Rc<dyn ResourceObserver>>,
    ) -> io::Result<Rc<RefCell<dyn loader::network::URLLoader>>> {
        let inner = loader::network::DefaultURLLoader::new(self.network.clone())?
            .with_image_types(image_types);
        Ok(Rc::new(RefCell::new(network::InstrumentedLoader { inner, observer })))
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
                let allocator = context.memory_allocator.child("Page");
                let rendering = crate::PageRendering::default_in(
                    &allocator,
                    context.options.fonts.render,
                    Some(crate::InteractionModule::default()),
                );
                let mut config = crate::PageConfig::new(&context, 320.5, 240.0, rendering);
                config.allocator = Some(allocator);
                config.scripts = crate::ScriptConfig::Enabled;
                let mut page = Page::new(config).unwrap();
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
    fn media_capabilities_follow_the_selected_profile() {
        use crate::DefaultMediaProvider as Media;
        for (provider, audio, video) in [
            (None, false, false),
            (Some(Media::audio_only()), true, false),
            (Some(Media::video_only()), false, true),
            (Some(Media::default()), true, true),
        ] {
            let mut context = BrowserContext::default();
            if let Some(provider) = provider {
                context.media = Some(Arc::new(provider));
            }
            let host = context.page_environment(layout::values::Size { width: 320., height: 240. });
            let playback = &host.web_api.media;
            let supported = |mime| !playback.supports_type(mime).as_str().is_empty();
            assert_eq!(supported("audio/mpeg"), audio);
            assert_eq!(supported("audio/mp4"), audio);
            assert_eq!(supported("video/webm"), video);
            assert_eq!(supported(r#"video/webm; codecs="av01.0.04M.08""#), video);
            assert_eq!(supported(r#"video/webm; codecs="av01.0.04M.08,opus""#), audio && video);
            assert_eq!(playback.can_load("https://page.test/untyped", ""), audio || video);
            assert_eq!(playback.audio().is_some(), audio);
        }
    }

    #[test]
    fn platform_first_frame_service_does_not_enable_playback() {
        crate::test_thread::run(|| {
            use std::sync::atomic::{AtomicBool, Ordering};
            use std::time::Duration;

            let called = Arc::new(AtomicBool::new(false));
            let mut context = BrowserContext::default();
            // Exercise HTMLMediaElement with its Web IDL installed but no
            // playback provider. A bare context only has core HTML bindings.
            context.features.web_api.register(crate::web_modules::HTMLMedia);
            context.options.media.first_frame = Some(Arc::new({
                let called = called.clone();
                move |_, _| {
                    called.store(true, Ordering::Relaxed);
                    Err(io::Error::other("unexpected video decode"))
                }
            }));
            let allocator = context.memory_allocator.child("Page");
            let rendering = crate::PageRendering::default_in(
                &allocator,
                context.options.fonts.render,
                Some(crate::InteractionModule::default()),
            );
            let mut config = crate::PageConfig::new(&context, 320., 240., rendering);
            config.allocator = Some(allocator);
            config.scripts = crate::ScriptConfig::Enabled;
            let mut page = Page::new(config).unwrap();
            page.Navigate("data:text/html,%3Cvideo%20src='data:video/webm;base64,AA=='%3E%3C/video%3E").unwrap();
            let limit = std::time::Instant::now() + Duration::from_secs(5);
            while page.IsLoading() {
                assert!(std::time::Instant::now() < limit, "media blocked the load event");
                page.RunFor(Duration::from_millis(1)).unwrap();
            }
            let result = page.Evaluate(r#"
                const video = document.querySelector('video');
                if (!(video instanceof HTMLVideoElement) || video.canPlayType('video/webm') !== '')
                    throw Error('unexpected playback capability');
                if (!video.error || video.error.code !== 4 || video.networkState !== 3)
                    throw Error('expected unsupported source');
            "#, "fixture:no-playback").unwrap();
            assert!(result.Succeeded(), "{:?}", result.exception);
            assert!(!called.load(Ordering::Relaxed));
        });
    }

    #[test]
    fn contexts_supply_separate_devices_and_per_owner_font_providers() {
        crate::test_thread::run(|| {
            use std::sync::atomic::{AtomicUsize, Ordering};
            let make = |max_touch_points: i32| {
                let mut platform = platform::ContextOptions::default();
                platform.media.audio = Some(Arc::new(crate::media::NullAudioDeviceFactory));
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
                        options: platform,
                        ..BrowserContext::default()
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
            assert!(Arc::ptr_eq(host.media.audio.as_ref().unwrap(), first.options.media.audio.as_ref().unwrap()));
            assert!(!Arc::ptr_eq(
                host.media.audio.as_ref().unwrap(),
                second.options.media.audio.as_ref().unwrap()
            ));
            let _page = first.create_page(host, None, None).unwrap();
            assert_eq!(first_count.load(Ordering::Relaxed), 1);
            let _canvas = crate::page::CreateWorkerCanvasServicesWithFonts(&first.options.fonts);
            assert_eq!(first_count.load(Ordering::Relaxed), 2);
            assert_eq!(second_count.load(Ordering::Relaxed), 0);
        });
    }
}
