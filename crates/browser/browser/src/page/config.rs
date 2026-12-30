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
    /// Allow touch gestures to change the visual viewport scale.
    pub touch_zoom: bool,
    /// Leave clipping to the embedding viewport for edge-to-edge content.
    pub main_frame_clips_content: bool,
    /// None preserves the scrollbar theme supplied by the platform.
    pub overlay_scrollbars: Option<bool>,
}

impl Default for PagePreferences {
    fn default() -> Self {
        Self {
            prefers_reduced_motion: false,
            smooth_scrolling: true,
            touch_zoom: false,
            main_frame_clips_content: true,
            overlay_scrollbars: None,
        }
    }
}

/// Creation inputs for a single view. The initial size is in CSS pixels.
/// Page borrows the context and platform only while assembling its engines.
pub struct PageConfig<'a> {
    pub context: &'a crate::BrowserContext,
    pub size: layout::values::Size,
    pub scale: f64,
    pub platform: Option<&'a PageServices>,
    pub display: Option<platform::display::DisplayProperties>,
    pub preferences: PagePreferences,
    /// Scripted Windows require the Document's interaction services.
    pub interaction: Option<InteractionModule>,
    pub scripts: ScriptConfig,
    pub client: Option<Rc<RefCell<dyn PageClient>>>,
    pub session_storage: Option<Arc<SessionStorageNamespace>>,
    pub wake: Option<URLWakeCallback>,
}

impl<'a> PageConfig<'a> {
    /// Pass the value captured by WindowServices::page_services on the UI sequence.
    pub fn new(
        context: &'a crate::BrowserContext,
        width: f64,
        height: f64,
        platform: &'a PageServices,
    ) -> Self {
        Self {
            platform: Some(platform),
            ..Self::standalone(context, width, height)
        }
    }

    /// Use the shared context without any window services.
    pub fn standalone(context: &'a crate::BrowserContext, width: f64, height: f64) -> Self {
        Self {
            interaction: Some(InteractionModule::FULL),
            scripts: ScriptConfig::default(),
            ..Self::preview(context, width, height)
        }
    }

    /// A passive document. Load, animate and paint through the normal Page
    /// lifecycle without creating a script realm or widget input controllers.
    #[inline(always)]
    pub fn preview(context: &'a crate::BrowserContext, width: f64, height: f64) -> Self {
        Self {
            context,
            size: layout::values::Size { width, height },
            scale: 1.0,
            platform: None,
            display: None,
            preferences: PagePreferences::default(),
            interaction: None,
            scripts: ScriptConfig::Disabled,
            client: None,
            session_storage: None,
            wake: None,
        }
    }
}

impl Page {
    /// Assemble a standalone or hosted Page using one profile's services.
    /// The caller drives task turns and supplies any external compositor.
    #[inline(always)]
    pub fn new(config: PageConfig<'_>) -> io::Result<Self> {
        let allocator = config.context.memory_allocator.child("Page");
        Self::new_in(config, allocator)
    }

    /// Share one Page owner with an external compositor created before the Page.
    #[inline(always)]
    pub fn new_in(config: PageConfig<'_>, allocator: crate::MemoryAllocator) -> io::Result<Self> {
        Self::WithOutputIn(config, allocator, PageOutput::COMPOSITED)
    }

    /// Select how this Page publishes its paint artifact. Existing constructors
    /// use the composited path, including Pages driven by an external compositor.
    #[inline(always)]
    pub fn with_output(config: PageConfig<'_>, output: PageOutput) -> io::Result<Self> {
        let allocator = config.context.memory_allocator.child("Page");
        Self::WithOutputIn(config, allocator, output)
    }

    #[inline(always)]
    fn WithOutputIn(
        config: PageConfig<'_>,
        allocator: crate::MemoryAllocator,
        output: PageOutput,
    ) -> io::Result<Self> {
        // Select the Window entry points at the embedding call site. Keep
        // the shared assembly path free of references to scripted Windows.
        let bindings = match config.scripts {
            ScriptConfig::Disabled => None,
            _ => Some(&WindowBindings::SCRIPTED),
        };
        Self::AssembleConfig(config, allocator, bindings, output)
    }

    fn AssembleConfig(
        config: PageConfig<'_>,
        allocator: crate::MemoryAllocator,
        bindings: Option<&'static WindowBindings>,
        output: PageOutput,
    ) -> io::Result<Self> {
        let PageConfig {
            context,
            size,
            scale,
            platform,
            display,
            preferences,
            interaction,
            scripts,
            client,
            session_storage,
            wake,
        } = config;
        if !scale.is_finite()
            || scale <= 0.0
            || [size.width, size.height]
                .iter()
                .any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid Page viewport or scale",
            ));
        }

        if !output.supports_interaction && interaction.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "snapshot output requires a passive Page",
            ));
        }
        if interaction.is_none() && bindings.is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "scripted Windows require an interaction module",
            ));
        }
        let mut host = context.page_environment_in(size, allocator);
        // WebFrameWidgetImpl::SetZoomInternal projects the CSS viewport into
        // LayoutUnits once. The initial browser zoom is one.
        host.environment.device_pixel_ratio = scale;
        host.environment.layout_zoom_factor = scale;
        host.environment.prefers_reduced_motion = preferences.prefers_reduced_motion;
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
        let mut page = context.assemble_page(host, client, scripting, interaction, output)?;
        page.state.settings.main_frame_clips_content.set(preferences.main_frame_clips_content);
        if preferences.touch_zoom {
            // WebViewImpl::SetDefaultPageScaleLimits. Layout supplies the
            // content-fit minimum once the document has a LayoutView.
            page.state.visual_viewport.constraints.borrow_mut().Resize(size);
            let mut zoom = page.state.visual_viewport.zoom.borrow_mut();
            let mut settings = zoom.Settings();
            settings.maximum_scale = 5.0;
            settings.double_tap_to_zoom_enabled = true;
            zoom.SetScaleAndSettings(1.0, settings);
            page.state.widget.UpdatePageScale(&zoom);
        }
        if let Some(services) = platform.filter(|_| interaction.is_some()) {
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
