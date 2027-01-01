//! The public assembly options for an independent Page.
use super::*;

use platform::host::PageServices;

/// Each scripted Page owns a fresh runtime on its document sequence.
#[derive(Default)]
pub enum ScriptConfig {
    #[default]
    Enabled,
    Disabled,
    /// Use the profile's provider with a budget below this thread's stack.
    WithStackSize(std::num::NonZeroUsize),
    Custom(crate::browser_context::PageScripting),
}

impl ScriptConfig {
    fn create(
        self,
        context: &crate::BrowserContext,
        memory_allocator: &crate::MemoryAllocator,
        services: Option<&PageServices>,
        wake: Option<&URLWakeCallback>,
        console: Option<javascript::javascript_runtime::ConsoleSink>,
    ) -> Option<crate::browser_context::PageScripting> {
        let max_stack_size = match self {
            Self::Disabled => return None,
            Self::Custom(scripting) => return Some(scripting),
            Self::Enabled => None,
            Self::WithStackSize(bytes) => Some(bytes),
        };
        let provider = context.script.as_ref()?;
        let options = crate::RuntimeOptions {
            console,
            memory_allocator: memory_allocator.clone(),
            max_stack_size,
            intl: context.intl.clone(),
            default_time_zone: services.and_then(|s| s.time_zone.clone()),
            wasm: context.wasm.clone(),
        };
        let workers = context.threads.workers.clone().or_else(|| {
            let create = context.features.worker_threads?;
            Some(create(context, provider.clone(), options.clone(), wake?.clone()))
        });
        Some(crate::browser_context::PageScripting {
            runtime: provider.create_runtime(options),
            workers,
        })
    }
}

/// Settings selected by the embedder, independent of native platform services.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PagePreferences {
    pub prefers_reduced_motion: bool,
    pub smooth_scrolling: bool,
    /// Allow pinch gestures on web content, independently of the layout viewport.
    pub touch_zoom: bool,
    /// Resolve a mobile layout viewport and fit wide content to the widget.
    pub viewport_enabled: bool,
    /// Honor the document's viewport meta tag when resolving that viewport.
    pub viewport_meta_enabled: bool,
    /// Leave clipping to the embedding viewport for edge-to-edge content.
    pub main_frame_clips_content: bool,
    /// WebPreferences::hide_scrollbars suppresses scrollbar creation.
    /// The viewport and its contents remain scrollable.
    pub hide_scrollbars: bool,
    /// None preserves the scrollbar theme supplied by the platform.
    pub overlay_scrollbars: Option<bool>,
}

impl Default for PagePreferences {
    fn default() -> Self {
        Self {
            prefers_reduced_motion: false,
            smooth_scrolling: true,
            touch_zoom: true,
            viewport_enabled: false,
            viewport_meta_enabled: false,
            main_frame_clips_content: true,
            hide_scrollbars: false,
            overlay_scrollbars: None,
        }
    }
}

/// Creation inputs for a single view. The initial size is in CSS pixels.
/// Page borrows the context and platform only while assembling its engines.
pub struct PageConfig<'a> {
    pub rendering: PageRendering,
    /// Share the allocation owner with an external compositor, if supplied.
    pub allocator: Option<crate::MemoryAllocator>,
    pub context: &'a crate::BrowserContext,
    pub size: layout::values::Size,
    pub scale: f64,
    pub platform: Option<&'a PageServices>,
    pub display: Option<platform::display::DisplayProperties>,
    pub preferences: PagePreferences,
    pub scripts: ScriptConfig,
    pub client: Option<Rc<RefCell<dyn PageClient>>>,
    pub session_storage: Option<Arc<SessionStorageNamespace>>,
    pub wake: Option<URLWakeCallback>,
}

impl<'a> PageConfig<'a> {
    /// Supply the live engines, including interaction. Scripting and platform services
    /// are independent inputs and default to absent.
    #[inline(always)]
    pub fn new(
        context: &'a crate::BrowserContext,
        width: f64,
        height: f64,
        rendering: PageRendering,
    ) -> Self {
        Self {
            context,
            rendering,
            allocator: None,
            size: layout::values::Size { width, height },
            scale: 1.0,
            platform: None,
            display: None,
            preferences: PagePreferences::default(),
            scripts: ScriptConfig::Disabled,
            client: None,
            session_storage: None,
            wake: None,
        }
    }
}

impl Page {
    /// Assemble the selected engines once, before the first frame is created.
    #[inline(always)]
    pub fn new(config: PageConfig<'_>) -> io::Result<Self> {
        // Select the Window entry points at the embedding call site. Keep
        // the shared assembly path free of references to scripted Windows.
        let bindings = match config.scripts {
            ScriptConfig::Disabled => None,
            _ => Some(&WindowBindings::SCRIPTED),
        };
        Self::AssembleConfig(config, bindings)
    }

    fn AssembleConfig(
        config: PageConfig<'_>,
        bindings: Option<&'static WindowBindings>,
    ) -> io::Result<Self> {
        let PageConfig {
            rendering,
            allocator,
            context,
            size,
            scale,
            platform,
            display,
            preferences,
            scripts,
            client,
            session_storage,
            wake,
        } = config;
        let maximum_page_scale = if !preferences.touch_zoom {
            1.0
        } else if preferences.viewport_enabled {
            5.0
        } else {
            context.options.desktop_maximum_page_scale
        };
        if !scale.is_finite()
            || scale <= 0.0
            || !maximum_page_scale.is_finite()
            || maximum_page_scale < 1.0
            || [size.width, size.height]
                .iter()
                .any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Page viewport or scale",
            ));
        }

        rendering.validate_page(bindings.is_some())?;
        let allocator = allocator.unwrap_or_else(|| context.memory_allocator.child("Page"));
        let mut host = context.page_environment_in(size, allocator);
        // WebFrameWidgetImpl::SetZoomInternal projects the CSS viewport into
        // LayoutUnits once. The initial browser zoom is one.
        host.environment.device_pixel_ratio = scale;
        host.environment.layout_zoom_factor = scale;
        host.environment.prefers_reduced_motion = preferences.prefers_reduced_motion;
        // WebViewImpl::ApplyWebPreferences (web_view_impl.cc:1666).
        if let Some(viewport) = host.viewport.as_mut() {
            viewport.hide_scrollbars = preferences.hide_scrollbars;
        }
        if let Some(metrics) = host.environment.scrollbar_theme.as_mut() {
            if let Some(services) = platform {
                (services.scrollbar_theme)(metrics);
            }
            if let Some(overlay) = preferences.overlay_scrollbars {
                metrics.uses_overlay_scrollbars = overlay;
            }
        }
        crate::UpdateWebNativeThemeScrollbarPartSizes(&mut host.environment);

        let console = client.as_ref().and_then(|client| client.borrow().ConsoleSink());
        let scripting = scripts.create(context, &host.memory_allocator, platform, wake.as_ref(), console)
            .zip(bindings);
        let interactive = rendering.interaction.is_some();
        if !interactive && bindings.is_some() && scripting.is_none() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "scripted preview requires a script provider",
            ));
        }
        let mut page = context.assemble_page(host, client, scripting, rendering)?;
        page.state.settings.main_frame_clips_content.set(preferences.main_frame_clips_content);
        // Blink web_preferences.h:163-164,320-331 and web_view_impl.cc:
        // 1783-1784,1874-1875,3166-3180. Only mobile layout resolves a
        // separate CSS width. Desktop pinch uses the widget's layout size.
        if preferences.viewport_enabled {
            page.state.visual_viewport.constraints.borrow_mut().EnableViewport(
                size, preferences.viewport_meta_enabled, preferences.touch_zoom,
            );
        }
        if preferences.touch_zoom {
            let mut zoom = page.state.visual_viewport.zoom.borrow_mut();
            let mut settings = zoom.Settings();
            settings.maximum_scale = maximum_page_scale;
            settings.double_tap_to_zoom_enabled = preferences.viewport_enabled;
            zoom.SetScaleAndSettings(1.0, settings);
            page.state.widget.UpdatePageScale(&zoom);
        }
        if let Some(services) = platform.filter(|_| interactive) {
            page.Apply(PageHostInput::NativeFileReader(
                services.files.create_reader()?,
            ))?;
            page.Apply(PageHostInput::TextPreferences(services.text.clone()))?;
            page.Apply(PageHostInput::KillRing((services.kill_ring)()))?;
            page.Apply(services.cursor_size.into())?;
        }
        if let Some(display) = display {
            page.Apply(PageHostInput::ScreenInfo(display.screen))?;
            if let Some(insets) = display.safe_area {
                page.Apply(PageHostInput::SafeAreaInsets(insets))?;
            }
        }
        page.Apply(PageHostInput::ScrollAnimatorEnabled(
            preferences.smooth_scrolling,
        ))?;
        if let Some(namespace) = session_storage {
            page.Apply(PageHostInput::SessionStorageNamespace(namespace))?;
        }
        if let Some(wake) = wake {
            page.Apply(PageHostInput::LoadingWakeCallback(wake))?;
        }
        Ok(page)
    }
}
