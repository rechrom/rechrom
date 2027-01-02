//! Web implementation of FontCache's platform queries (font_cache.cc:229-253).
//! The browser decides which CSS families to try. We only probe that family,
//! then open its worker-independent typeface when the engine requests it.
mod canvas_font;
mod outlines;
mod strike;

use font_engine::{
    description::{FontFace, FontFallbackRole, FontHeight},
    embedder::{FontBackendGlyphMetrics, OpenTypeFont, PlatformFont, SharedFontBytes},
    system::{
        FontContextVersion, SystemFontAnswer as Answer, SystemFontFace, SystemFontFaceId,
        SystemFontProvider, SystemFontQuery as Query, SystemFontRequest,
    },
};
use foundation::LayoutUnit;
use platform::font::FontServices;
use skia::include::core::SkFontArguments::Coordinate;
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex},
};

#[link(wasm_import_module = "fonts")]
extern "C" {
    fn available() -> bool;
    fn register(
        id: u32, data: *const u8, len: usize, axes: *const Coordinate, count: usize,
        groups: *const u8, group_count: usize, features: *const u8, feature_count: usize,
    ) -> u32;
    fn snaps_advances(id: u32, glyph: u32, advance: f64) -> bool;
    fn matches(name: *const u8, len: usize, scalar: u32) -> bool;
    fn alternate_spacing(
        css: *const u8,
        len: usize,
        lang: *const u8,
        n: usize,
        size: f32,
        weight: u32,
        italic: bool,
        scalars: *const u32,
        count: usize,
        out: *mut f32,
    );
    fn used_font_height(
        css: *const u8,
        len: usize,
        lang: *const u8,
        n: usize,
        size: f32,
        weight: u32,
        italic: bool,
        scalars: *const u32,
        count: usize,
        out: *mut f32,
    ) -> bool;
}

pub struct WebFontProvider;

impl platform::font::FontProvider for WebFontProvider {
    fn create_services(&self) -> FontServices {
        let mut services = FontServices::default();
        // Even with system lookup disabled the embedder owns every raster face.
        services.create_from_data = Some(Arc::new(create_from_data));
        if unsafe { available() } {
            if let Some(engine) = services.engines.outlines.take() {
                services.engines.outlines = Some(Arc::new(outlines::WebOutlines(engine)));
            }
            let cache = Arc::new(Mutex::new(VecDeque::new()));
            services.engines.raster = Some(Arc::new(raster::FontRasterBackendFactory::new(
                services.render,
            )));
            services.create_provider = Arc::new(move || {
                Box::new(Provider {
                    cache: cache.clone(),
                    version: FontContextVersion::default(),
                    faces: HashMap::new(),
                })
            });
        }
        services
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Selection {
    family: String,
    generic: bool,
    weight: u16,
    italic: bool,
    locale: String,
}

impl Selection {
    fn weight_for_strike(&self, synthetic_bold: bool) -> u32 {
        u32::from(if synthetic_bold {
            self.weight.max(700)
        } else {
            self.weight
        })
    }

    fn descriptor(&self) -> FontFace {
        FontFace {
            family: self.family.clone(),
            resolved_family: self.family.clone(),
            metrics_family: self.family.clone(),
            weight: self.weight.into(),
            italic: self.italic,
            fallback_locales: vec![self.locale.clone()],
            ..Default::default()
        }
    }

    fn open(&self) -> SharedFontBytes {
        let css = if self.generic {
            self.family.clone()
        } else {
            format!(
                "\"{}\"",
                self.family.replace('\\', "\\\\").replace('"', "\\\"")
            )
        };
        let face = Arc::new(Face {
            selection: self.clone(),
            css,
            data: None,
            map: Mutex::default(),
        });
        let typeface = strike::typeface(face.clone());
        SharedFontBytes::from_platform(face).with_platform_typeface(0, typeface)
    }
}

type Cache = Arc<Mutex<VecDeque<(Selection, SharedFontBytes)>>>;

struct Provider {
    // Page and toolbar have independent query IDs, but matching selections
    // share SkTypeface identity (and thus SkStrikeCache) across workers.
    cache: Cache,
    version: FontContextVersion,
    faces: HashMap<SystemFontFaceId, Selection>,
}

impl SystemFontProvider for Provider {
    fn SetContextVersion(&mut self, version: FontContextVersion) {
        self.version = version;
        self.faces.clear();
        self.cache.lock().unwrap().clear();
    }

    fn Resolve(&mut self, request: &SystemFontRequest) -> Answer {
        if request.context_version != self.version {
            return Answer::Unavailable;
        }
        let (family, weight, italic, locale, generic) = match &request.query {
            Query::OpenFace { id } => {
                let Some(key) = self.faces.get(id) else {
                    return Answer::Unavailable;
                };
                let mut cache = self.cache.lock().unwrap();
                let entry = cache
                    .iter()
                    .position(|(s, _)| s == key)
                    .and_then(|i| cache.remove(i))
                    .unwrap_or_else(|| (key.clone(), key.open()));
                let mut face = key.descriptor();
                face.bytes = entry.1.clone();
                if cache.len() >= 64 {
                    cache.pop_front();
                }
                cache.push_back(entry);
                return Answer::Face(face);
            }
            Query::MatchFamily {
                family,
                weight,
                italic,
                locale,
            } => (family.as_str(), *weight, *italic, locale.as_str(), false),
            Query::MatchGeneric {
                generic,
                weight,
                italic,
                locale,
            } => {
                let name = match generic.as_str() {
                    "-webkit-standard" => "serif",
                    "serif" | "sans-serif" | "monospace" | "cursive" | "fantasy" | "system-ui"
                    | "math" => generic,
                    _ => return Answer::Unavailable,
                };
                (name, *weight, *italic, locale.as_str(), true)
            }
            Query::Fallback {
                weight,
                italic,
                locale,
                ..
            } => ("sans-serif", *weight, *italic, locale.as_str(), true),
            // Canvas cannot verify a PostScript or full name for src:local().
            Query::MatchUniqueName { .. } => return Answer::Unavailable,
        };
        if !generic
            && (family.chars().any(char::is_control)
                || !unsafe { matches(family.as_ptr(), family.len(), 0) })
        {
            return Answer::Unavailable;
        }
        let key = Selection {
            family: family.into(),
            generic,
            weight: weight.round().clamp(1., 1000.) as u16,
            italic,
            locale: locale.into(),
        };
        let mut face = key.descriptor();
        match &request.query {
            Query::MatchGeneric { generic, .. } => face.family = generic.clone(),
            Query::Fallback { .. } => face.fallback_role = FontFallbackRole::kText,
            _ => {}
        }
        let id = self
            .faces
            .iter()
            .find(|(_, v)| **v == key)
            .map(|(id, _)| id.clone())
            .unwrap_or_else(|| {
                SystemFontFaceId(format!("canvas:{}:{}", self.version.0, self.faces.len()))
            });
        self.faces.entry(id.clone()).or_insert(key);
        Answer::Faces(vec![SystemFontFace { id, face }])
    }
}

// Canvas takes Unicode, SkStrike takes u16 glyphs. Never truncate a scalar
// or recycle an ID while a retained text blob can still name it.
#[derive(Default)]
struct GlyphMap {
    ids: HashMap<u32, u16>,
    scalars: Vec<u32>,
    // Keep the scalar fast path and allocate text only for compound glyphs.
    graphemes: [HashMap<Arc<[u16]>, u16>; 2],
    text: HashMap<u16, (Arc<[u16]>, bool)>,
}

// A downloaded face keeps its original SFNT and HarfRust glyph IDs. Only
// the worker-local Canvas copy uses a private character per glyph.
struct DataFace {
    id: u32,
    kind: u32,
    coordinates: Box<[Coordinate]>,
    tables: Arc<canvas_font::CanvasFont>,
    font: Arc<OpenTypeFont>,
}

impl DataFace {
    fn new(font: Arc<OpenTypeFont>, coordinates: &[Coordinate], tables: Arc<canvas_font::CanvasFont>) -> Self {
        use std::sync::atomic::{AtomicU32, Ordering};
        static NEXT: AtomicU32 = AtomicU32::new(1);
        let mut face = Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            kind: 0,
            coordinates: coordinates.into(),
            tables,
            font,
        };
        face.kind = face.register();
        face
    }

    fn register(&self) -> u32 {
        let bytes = self.font.SourceBytes();
        let axes = &self.coordinates;
        // Both SequentialMapGroup and feature tags use OpenType byte order.
        // All slices are borrowed only for this synchronous worker import.
        let groups = &self.tables.groups;
        let features = &self.tables.features;
        unsafe {
            register(
                self.id, bytes.as_ptr(), bytes.len(), axes.as_ptr(), axes.len(),
                groups.as_ptr().cast(), groups.len(), features.as_ptr().cast(), features.len(),
            )
        }
    }

    fn uses_canvas(&self) -> bool {
        self.kind != 0
    }

    fn color(&self) -> bool {
        self.kind & 2 != 0
    }

    fn variable(&self) -> bool {
        self.kind & 4 != 0
    }

    fn family(&self) -> String {
        format!("RechromData{}", self.id)
    }
}

fn create_from_data(bytes: &SharedFontBytes) -> Option<SharedFontBytes> {
    let font = Arc::new(OpenTypeFont::new_shared(bytes.clone(), 0, 1., &[]));
    let tables = Arc::new(canvas_font::tables(&font));
    let data = DataFace::new(font, &[], tables);
    let subpixel_positioning = if data.uses_canvas() && !data.color() {
        data.font.GlyphForCharacter(0x20)
            .filter(|glyph| (1..=65534).contains(glyph))
            .map(|glyph| !unsafe { snaps_advances(data.id, glyph, data.font.HorizontalAdvance(glyph)) })
    } else {
        None
    };
    let family = data.family();
    let face = Arc::new(Face {
        css: family.clone(),
        selection: Selection {
            family,
            generic: false,
            weight: 400,
            italic: false,
            locale: String::new(),
        },
        data: Some(data),
        map: Mutex::default(),
    });
    Some(bytes.with_platform_typeface_and_positioning(
        0,
        strike::typeface(face),
        subpixel_positioning,
    ))
}

struct Face {
    selection: Selection,
    css: String,
    data: Option<DataFace>,
    map: Mutex<GlyphMap>,
}

impl Face {
    // Layout and raster run in distinct WorkerGlobalScopes. Each needs its
    // own FontFaceSet entry, including after eviction from the JS cache.
    fn ensure_registered(&self) -> bool {
        self.data.as_ref().is_none_or(|data| data.uses_canvas() && data.register() != 0)
    }

    fn glyph_text(&self, id: u16) -> (u32, Option<Arc<[u16]>>, bool) {
        if self.data.is_some() {
            return (canvas_font::GLYPH_BASE + u32::from(id), None, false);
        }
        let map = self.map.lock().unwrap();
        let scalar = map
            .scalars
            .get(usize::from(id).wrapping_sub(1))
            .copied()
            .unwrap_or(0xfffd);
        match map.text.get(&id) {
            Some((text, emoji)) => (scalar, Some(text.clone()), *emoji),
            None => (scalar, None, false),
        }
    }
}

impl PlatformFont for Face {
    fn family(&self) -> &str {
        &self.selection.family
    }

    fn glyph_for_grapheme(&self, text: &[u16], emoji: bool) -> Option<u16> {
        let mut map = self.map.lock().unwrap();
        let kind = usize::from(emoji);
        if let Some(&id) = map.graphemes[kind].get(text) {
            return Some(id);
        }
        if map.scalars.len() >= usize::from(u16::MAX) - 1 {
            return None;
        }
        let first = char::decode_utf16(text.iter().copied()).next()?.ok()?;
        map.scalars.push(first as u32);
        let id = map.scalars.len() as u16;
        let shared: Arc<[u16]> = text.into();
        map.graphemes[kind].insert(shared.clone(), id);
        map.text.insert(id, (shared, emoji));
        Some(id)
    }

    fn fallback_glyph_metrics(
        &self,
        size: f32,
        synthetic_bold: bool,
        scalar: u32,
    ) -> Option<FontBackendGlyphMetrics> {
        let s = &self.selection;
        let mut metrics = [0.; 5];
        unsafe {
            strike::measure(
                self.css.as_ptr(),
                self.css.len(),
                s.locale.as_ptr(),
                s.locale.len(),
                size,
                s.weight_for_strike(synthetic_bold),
                s.italic,
                scalar,
                metrics.as_mut_ptr(),
                std::ptr::null(),
                0,
            );
        }
        let [advance, x, y, right, bottom] = metrics;
        (advance > 0.).then_some(FontBackendGlyphMetrics {
            advance,
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }

    fn horizontal_alternate_spacing(
        &self,
        size: f32,
        synthetic_bold: bool,
        scalars: &[u32],
        changes: &mut [f32],
    ) {
        assert_eq!(scalars.len(), changes.len());
        let s = &self.selection;
        unsafe {
            alternate_spacing(
                self.css.as_ptr(),
                self.css.len(),
                s.locale.as_ptr(),
                s.locale.len(),
                size,
                s.weight_for_strike(synthetic_bold),
                s.italic,
                scalars.as_ptr(),
                scalars.len(),
                changes.as_mut_ptr(),
            );
        }
    }

    fn used_font_height(
        &self,
        size: f32,
        synthetic_bold: bool,
        glyphs: &mut dyn Iterator<Item = u16>,
    ) -> Option<FontHeight> {
        // Only system faces delegate fallback to the host. Resolve the
        // strike's stable IDs before crossing the worker boundary, without
        // holding the glyph map lock across a host measurement.
        if self.data.is_some() {
            return None;
        }
        let scalars: Vec<u32> = {
            let map = self.map.lock().unwrap();
            glyphs
                .filter_map(|id| map.scalars.get(usize::from(id).checked_sub(1)?).copied())
                .collect()
        };
        if scalars.is_empty() {
            return None;
        }
        let s = &self.selection;
        let mut metrics = [0.; 2];
        let measured = unsafe {
            used_font_height(
                self.css.as_ptr(),
                self.css.len(),
                s.locale.as_ptr(),
                s.locale.len(),
                size,
                s.weight_for_strike(synthetic_bold),
                s.italic,
                scalars.as_ptr(),
                scalars.len(),
                metrics.as_mut_ptr(),
            )
        };
        measured.then(|| {
            FontHeight::new(
                LayoutUnit::FromFloatRound(metrics[0]),
                LayoutUnit::FromFloatRound(metrics[1]),
            )
        })
    }

    fn glyph(&self, scalar: u32) -> u16 {
        if char::from_u32(scalar).is_none_or(char::is_control)
            || matches!(scalar, 0xfe00..=0xfe0f | 0xe0100..=0xe01ef)
        {
            return 0;
        }
        if let Some(data) = &self.data {
            return data.font.GlyphForCharacter(scalar).unwrap_or(0) as u16;
        }
        let mut map = self.map.lock().unwrap();
        if let Some(&id) = map.ids.get(&scalar) {
            return id;
        }
        if map.scalars.len() >= usize::from(u16::MAX) - 1 {
            return 0;
        }
        let name = self.family();
        if !self.selection.generic && !unsafe { matches(name.as_ptr(), name.len(), scalar) } {
            if map.ids.len() < 65535 {
                map.ids.insert(scalar, 0);
            }
            return 0;
        }
        map.scalars.push(scalar);
        let id = map.scalars.len() as u16;
        map.ids.insert(scalar, id);
        id
    }
}
