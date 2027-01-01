use crate::{
    CompositorFactories, DisplaySchedulerEngine, MainThreadPolicy, PendingSwapParams,
    WindowScheduler,
};
use browser::{PageAssembly, PageFactories, PagePreferences};
use browser_window::WindowOptions;
use std::io;

impl Options {
    pub(crate) fn take_window_options(&mut self) -> io::Result<WindowOptions> {
        let preferences = self.page_preferences()?;
        let scheduler = self.display_scheduler.take().unwrap_or_else(|| {
            // Page and Display share physical BeginFrameIds and explicit swap
            // ACKs, so the default allows multiple swaps within one VSync.
            Box::new(DisplaySchedulerEngine::new(
                PendingSwapParams::default(),
                false,
                true,
            ))
        });
        Ok(WindowOptions {
            address: self.address.clone(),
            preferences,
            pages: PageAssembly::new(self.page, self.compositor),
            display: self.display,
            raster: self.compositor.raster,
            max_saved_frames: self.max_saved_frames,
            scheduler,
        })
    }

    fn bottom_navigation(&self) -> bool {
        self.layout
            .is_some_and(|layout| layout.navigation.at_bottom)
    }

    pub(crate) fn validate_layout(&self) -> io::Result<()> {
        if let Some(layout) = self.layout {
            layout.validate()?;
        }
        Ok(())
    }

    pub(crate) fn page_preferences(&self) -> io::Result<PagePreferences> {
        Ok(PagePreferences {
            prefers_reduced_motion: self.prefers_reduced_motion,
            smooth_scrolling: self.smooth_scrolling,
            touch_zoom: self.touch_zoom,
            viewport_enabled: self.viewport_enabled,
            viewport_meta_enabled: self.viewport_meta_enabled,
            // A floating toolbar leaves the area behind it visible. The
            // embedding viewport clips the page, outside the visual pan.
            main_frame_clips_content: !self.bottom_navigation(),
            overlay_scrollbars: overlay_scrollbars()?,
            ..PagePreferences::default()
        })
    }
}

/// Application settings supplied by the host. Defaults require neither a
/// writable working directory nor a listening socket.
pub struct Options {
    /// Used by every page, including the controls and replacement producers.
    pub page: PageFactories,
    pub compositor: CompositorFactories,
    /// Optional override for the window's presentation thread. Moved once at
    /// attachment. The default uses Viz's display scheduler on every backend.
    pub display_scheduler: Option<WindowScheduler>,
    /// Called once per window, on its display thread.
    pub display: fn(platform::font::FontRenderSettings) -> browser::DisplayEngines,
    /// This application's allocator. Pass a fresh root or a child of a host group.
    pub memory_allocator: browser::MemoryAllocator,
    /// Optional pool shared by all Pages. Without one, the last task or
    /// draw releases its decoded pixels immediately.
    pub discardable_memory: Option<browser::DiscardableMemoryAllocator>,
    /// Shared factory, never a shared VM. None runs pages without scripts.
    pub script: Option<std::sync::Arc<dyn browser::ScriptRuntimeProvider>>,
    /// Called once per profile. The empty set still installs the core DOM.
    pub features: fn(Option<&std::path::Path>) -> browser::WebFeatures,
    /// Shared by browser controls, content and dedicated workers.
    pub intl: Option<std::sync::Arc<browser::IntlProvider>>,
    /// Optional guest WebAssembly provider. JS bindings follow this selection.
    pub wasm: Option<browser::Wasm>,
    /// Web Crypto for pages and workers. None omits SubtleCrypto but retains
    /// platform entropy for getRandomValues and randomUUID.
    pub crypto: Option<std::sync::Arc<dyn browser::CryptoProvider>>,
    /// Shared media service. None keeps HTML elements and poster layout
    /// without playback, file decoders or software video codecs.
    pub media: Option<std::sync::Arc<dyn browser::MediaProvider>>,
    /// None uses the platform default. An override supplies the full set of
    /// services for controls, documents and worker canvases.
    pub fonts: Option<std::sync::Arc<dyn crate::FontProvider>>,
    /// Optional bitmap decoder and image encoder. Canvas drawing works without either.
    pub images: Option<std::sync::Arc<dyn browser::ImageProvider>>,
    /// None gives the entire surface to web content, including all input.
    pub layout: Option<crate::layout::BrowserLayout>,
    pub main_thread_policy: MainThreadPolicy,
    /// Per-window limit for full tab frames, including the selected tab.
    /// The selected tab always keeps its frame.
    pub max_saved_frames: usize,
    pub address: String,
    /// Full User-Agent override for this context. None uses Rechrom's
    /// platform-aware UA and Client Hints. Custom strings omit the hints.
    pub user_agent: Option<String>,
    pub width: u32,
    pub height: u32,
    pub smooth_scrolling: bool,
    /// Allow pinch gestures on web content, independently of the layout viewport.
    pub touch_zoom: bool,
    /// Resolve a mobile layout viewport and fit wide content to the widget.
    pub viewport_enabled: bool,
    /// Honor the document's viewport meta tag when resolving that viewport.
    pub viewport_meta_enabled: bool,
    pub device_scale_factor: f64,
    pub prefers_reduced_motion: bool,
    pub exit_after: Option<std::time::Duration>,
    /// A host-supplied directory for crash reports. None disables file output.
    pub working_directory: Option<std::path::PathBuf>,
    /// None selects an in-memory profile.
    pub user_data_dir: Option<std::path::PathBuf>,
}

impl Default for Options {
    fn default() -> Self {
        Self::with_intl(browser::IntlProvider::default())
    }
}

impl Options {
    /// Pass None to construct an application without any locale services.
    pub fn with_intl(intl: impl Into<Option<browser::IntlProvider>>) -> Self {
        Self {
            wasm: Some(browser::Wasm::default()),
            crypto: Some(std::sync::Arc::new(browser::DefaultCryptoProvider)),
            media: Some(std::sync::Arc::new(browser::DefaultMediaProvider::default())),
            images: Some(std::sync::Arc::new(browser::DefaultImageProvider)),
            ..Self::with_features(intl, crate::web_modules::full)
        }
    }

    /// Explicit assembly starts without Wasm, Web Crypto, media or bitmap providers so
    /// unselected backends can drop at link time.
    pub fn with_features(
        intl: impl Into<Option<browser::IntlProvider>>,
        features: fn(Option<&std::path::Path>) -> browser::WebFeatures,
    ) -> Self {
        Self {
            script: Some(std::sync::Arc::new(browser::QuickJsProvider)),
            features,
            ..Self::without_script(intl)
        }
    }

    /// Construct directly without linking QuickJS or optional web modules.
    pub fn without_script(intl: impl Into<Option<browser::IntlProvider>>) -> Self {
        Self {
            page: PageFactories::default(),
            compositor: CompositorFactories::default(),
            display: browser::DisplayEngines::new,
            display_scheduler: None,
            memory_allocator: Default::default(),
            discardable_memory: None,
            script: None,
            features: crate::web_modules::minimal,
            wasm: None,
            crypto: None,
            media: None,
            images: None,
            fonts: None,
            intl: intl.into().map(std::sync::Arc::new),
            layout: None,
            // Shared host policy, using the upper baseline in
            // components/viz/client/frame_eviction_manager.cc:37-50.
            max_saved_frames: 5,
            main_thread_policy: MainThreadPolicy::default(),
            address: "about:home".into(),
            user_agent: None,
            width: 1280,
            height: 800,
            smooth_scrolling: true,
            touch_zoom: true,
            viewport_enabled: false,
            viewport_meta_enabled: false,
            device_scale_factor: 1.0,
            prefers_reduced_motion: false,
            exit_after: None,
            working_directory: None,
            user_data_dir: None,
        }
    }
}

fn overlay_scrollbars() -> io::Result<Option<bool>> {
    match std::env::var("RECHROM_SCROLLBAR_MODE").as_deref() {
        Err(std::env::VarError::NotPresent) => Ok(None),
        Ok("classic") => Ok(Some(false)),
        Ok("overlay") => Ok(Some(true)),
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "RECHROM_SCROLLBAR_MODE must be classic or overlay",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_receives_the_selected_scheduler_with_its_pending_swap() {
        let mut options = Options::without_script(None);
        let mut scheduler = DisplaySchedulerEngine::new(PendingSwapParams::default(), false, true);
        let first = scheduler.DidSwapBuffers();
        options.display_scheduler = Some(Box::new(scheduler));

        let mut window = options.take_window_options().unwrap();
        assert!(options.display_scheduler.is_none());
        window.scheduler.DidReceiveSwapBuffersAck();
        assert_eq!(window.scheduler.DidSwapBuffers(), first + 1);

        let mut next = options.take_window_options().unwrap();
        assert_eq!(next.scheduler.DidSwapBuffers(), first);
    }
}

#[test]
fn application_selects_the_main_compositor_on_the_document_sequence() {
    // A snapshot cannot serve an interactive window. A default compositor
    // substituted by the runtime would make this invalid setup succeed.
    let factories = PageAssembly::new(
        PageFactories::default(),
        CompositorFactories {
            main: |_, _| Box::new(browser::SnapshotCompositor),
            ..Default::default()
        },
    );
    std::thread::Builder::new()
        .stack_size(browser_renderer::stack::SCRIPT)
        .spawn(move || {
            let context = browser::BrowserContext::with_script_provider(None);
            let rendering =
                factories.rendering(Default::default(), &context.memory_allocator);
            assert!(rendering.compositor.as_ref().unwrap().Layers().is_none());
            let config = browser::PageConfig::new(&context, 96., 64., rendering);
            assert!(matches!(browser::Page::new(config), Err(e) if e.kind() == std::io::ErrorKind::InvalidInput));
        })
        .unwrap()
        .join()
        .unwrap();
}
