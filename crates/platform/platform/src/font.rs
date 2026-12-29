//! An OS match. The font provider assigns face ids and owns font bytes.
use font_engine::description::FontVariation;

#[derive(Clone, Debug, PartialEq)]
pub struct HostFace {
    pub family: String,
    pub path: String,
    pub index: u32,
    pub weight: f64,
    pub italic: bool,
    pub locales: Vec<String>,
    pub color: bool,
    pub variations: Vec<FontVariation>,
    /// The exact native PostScript name also disambiguates CoreText TTC faces.
    pub unique_name: String,
}

pub use raster::FontRenderSettings;
use std::sync::{Arc, OnceLock};

/// Creates one set of services per browser context. The provider never owns
/// a Document, a CSS font selection or a network request.
pub trait FontProvider: Send + Sync {
    fn create_services(&self) -> FontServices;
}

/// Defer platform setup until the embedder has selected its provider.
/// An assembled context shares the same factories with all its consumers.
#[derive(Clone)]
pub struct Fonts {
    default: fn() -> FontServices,
    services: OnceLock<FontServices>,
}

impl Fonts {
    pub fn new(default: fn() -> FontServices) -> Self {
        Self {
            default,
            services: OnceLock::new(),
        }
    }

    pub fn resolve(&self) -> &FontServices {
        self.services.get_or_init(self.default)
    }
}

impl Default for Fonts {
    fn default() -> Self {
        Self::new(FontServices::default)
    }
}

impl From<FontServices> for Fonts {
    fn from(services: FontServices) -> Self {
        Self {
            services: services.into(),
            ..Self::default()
        }
    }
}

impl std::ops::Deref for Fonts {
    type Target = FontServices;
    fn deref(&self) -> &FontServices {
        self.resolve()
    }
}

impl std::ops::DerefMut for Fonts {
    fn deref_mut(&mut self) -> &mut FontServices {
        self.resolve();
        self.services.get_mut().unwrap()
    }
}

/// A Page and each worker create separate caches on their own sequence.
/// Only the immutable preferences and the thread-safe factories are shared.
pub type SystemFontProviderFactory =
    dyn Fn() -> Box<dyn font_engine::system::SystemFontProvider> + Send + Sync;

#[derive(Clone)]
pub struct FontServices {
    pub backend: Option<Arc<dyn font_engine::embedder::FontBackendFactory>>,
    /// Optional typeface creation for validated OpenType data from the loader.
    pub create_from_data: Option<Arc<font_engine::embedder::FontDataFactory>>,
    pub create_provider: Arc<SystemFontProviderFactory>,
    pub settings: font_engine::system::SystemFontSettings,
    pub render: FontRenderSettings,
}

/// Embedders without font discovery can still provide document and bundled
/// faces. A host lookup should finish immediately instead of staying pending.
struct NoSystemFonts;

impl font_engine::system::SystemFontProvider for NoSystemFonts {
    fn Resolve(
        &mut self,
        _: &font_engine::system::SystemFontRequest,
    ) -> font_engine::system::SystemFontAnswer {
        font_engine::system::SystemFontAnswer::Unavailable
    }
}

impl Default for FontServices {
    fn default() -> Self {
        Self {
            backend: None,
            create_from_data: None,
            create_provider: Arc::new(|| Box::new(NoSystemFonts)),
            settings: Default::default(),
            render: Default::default(),
        }
    }
}
