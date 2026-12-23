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
use std::sync::Arc;

/// A Page and each worker create separate caches on their own sequence.
/// Only the immutable preferences and the thread-safe factories are shared.
pub type SystemFontProviderFactory =
    dyn Fn() -> Box<dyn font_engine::system::SystemFontProvider> + Send + Sync;

#[derive(Clone)]
pub struct FontServices {
    pub backend: Option<Arc<dyn font_engine::embedder::FontBackendFactory>>,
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
            create_provider: Arc::new(|| Box::new(NoSystemFonts)),
            settings: Default::default(),
            render: Default::default(),
        }
    }
}
