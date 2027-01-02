//! Shared face resource. A platform strike can own a character map without
//! exposing its file. Such handles compare by identity, never by empty slices.
use std::{fmt, ops::Deref, sync::Arc};

/// Hash key for a live font backing. Keep the handle alive and confirm
/// pointer equality on a hit. This key does not identify a selected strike.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct FontStorageId(usize);

#[derive(Clone)]
pub struct SharedFontBytes(Arc<Backing>);

/// A platform face with stable glyph indices for the lifetime of its strikes.
/// As for SkTypeface, zero means missing. Glyphs are shared across sizes.
pub trait PlatformFont: Send + Sync {
    fn family(&self) -> &str;
    fn glyph(&self, scalar: u32) -> u16;

    /// An opaque host can expose a shaped grapheme as one stable strike ID.
    /// None keeps the shaper's original glyphs. Never used for a file-backed face.
    fn glyph_for_grapheme(&self, _text: &[u16], _emoji: bool) -> Option<u16> {
        None
    }

    /// Contextual spacing also depends on neighbouring glyphs resolved
    /// by the host's own fallback. Query their ink without claiming cmap
    /// coverage or assigning a glyph ID in this face.
    fn fallback_glyph_metrics(
        &self,
        _size: f32,
        _synthetic_bold: bool,
        _scalar: u32,
    ) -> Option<crate::resources::FontBackendGlyphMetrics> {
        None
    }

    /// Horizontal advance deltas for the OpenType halt feature, in strike
    /// pixels. The caller provides zeroes for unsupported alternates.
    fn horizontal_alternate_spacing(
        &self,
        _size: f32,
        _synthetic_bold: bool,
        _scalars: &[u32],
        _changes: &mut [f32],
    ) {
    }

    /// Some opaque typefaces do their own fallback. In that case a single
    /// run can use additional faces not exposed as individual SimpleFontData.
    /// Return their alphabetic line metrics (including leading) at strike size.
    fn used_font_height(
        &self,
        _size: f32,
        _synthetic_bold: bool,
        _glyphs: &mut dyn Iterator<Item = u16>,
    ) -> Option<crate::description::FontHeight> {
        None
    }
}

enum Backing {
    Platform(Arc<dyn PlatformFont>),
    Selected {
        bytes: SharedFontBytes,
        index: u32,
        face: Box<dyn std::any::Any + Send + Sync>,
        subpixel_positioning: Option<bool>,
    },
    Owned(Arc<[u8]>),
    Decoded(Box<[u8], memory_allocator::MemoryAllocator>),
    Static(&'static [u8]),
    Mapped(Box<dyn AsRef<[u8]> + Send + Sync>),
}

impl SharedFontBytes {
    /// Retain already validated OpenType data under its allocator. The
    /// producer validates the file before publishing it to a catalog.
    pub fn from_decoded(bytes: Vec<u8>, owner: &memory_allocator::MemoryAllocator) -> Self {
        // A cached face can outlive the decoder by many navigations. Release
        // the decoder's growth capacity when publishing immutable font data.
        let data = owner.adopt_vec(bytes).into_boxed_slice();
        Self(Arc::new(Backing::Decoded(data)))
    }

    pub fn from_platform(font: Arc<dyn PlatformFont>) -> Self {
        Self(Arc::new(Backing::Platform(font)))
    }

    pub fn platform_font(&self) -> Option<&dyn PlatformFont> {
        match &*self.storage().0 {
            Backing::Platform(font) => Some(&**font),
            _ => None,
        }
    }

    pub fn has_face(&self) -> bool {
        self.platform_font().is_some() || !self.is_empty()
    }

    /// Share the embedder's immutable platform typeface with its backend.
    /// Selections belong to one collection entry, never the cached file.
    /// Shaping uses the underlying file or the platform character map.
    pub fn with_platform_typeface<T: Send + Sync + 'static>(&self, index: u32, face: T) -> Self {
        self.with_platform_typeface_and_positioning(index, face, None)
    }

    /// Preserve host positioning with the selected strike. A file can have
    /// multiple faces, and its design advances alone cannot report hinting.
    pub fn with_platform_typeface_and_positioning<T: Send + Sync + 'static>(
        &self,
        index: u32,
        face: T,
        subpixel_positioning: Option<bool>,
    ) -> Self {
        Self(Arc::new(Backing::Selected {
            bytes: self.storage().clone(),
            index,
            face: Box::new(face),
            subpixel_positioning,
        }))
    }

    pub fn platform_typeface<T: 'static>(&self, index: u32) -> Option<&T> {
        match &*self.0 {
            Backing::Selected { index: i, face, .. } if *i == index => face.downcast_ref(),
            _ => None,
        }
    }

    pub fn subpixel_positioning(&self, index: u32) -> Option<bool> {
        match &*self.0 {
            Backing::Selected { index: i, subpixel_positioning, .. } if *i == index => {
                *subpixel_positioning
            }
            _ => None,
        }
    }

    fn storage(&self) -> &Self {
        match &*self.0 {
            Backing::Selected { bytes, .. } => bytes,
            _ => self,
        }
    }

    /// Hash input for ptr_eq. A selected face shares its underlying resource.
    /// Opaque platform fonts have no byte slice, so use the retained backing
    /// instead of the common empty-slice pointer. Callers keep the resource
    /// alive and still test ptr_eq on a hit.
    pub fn storage_identity(&self) -> FontStorageId {
        let storage = self.storage();
        FontStorageId(match &*storage.0 {
            Backing::Owned(bytes) => bytes.as_ptr() as usize,
            Backing::Static(bytes) => bytes.as_ptr() as usize,
            _ => Arc::as_ptr(&storage.0) as usize,
        })
    }

    /// Whether these handles retain the same underlying storage, without reading it.
    pub fn ptr_eq(a: &Self, b: &Self) -> bool {
        let (a, b) = (a.storage(), b.storage());
        Arc::ptr_eq(&a.0, &b.0)
            || match (&*a.0, &*b.0) {
                (Backing::Owned(a), Backing::Owned(b)) => Arc::ptr_eq(a, b),
                (Backing::Static(a), Backing::Static(b)) => std::ptr::eq(*a, *b),
                _ => false,
            }
    }

    /// Retain bytes embedded in the executable without copying them. Repeated
    /// handles to the same static slice preserve resource identity across
    /// Document and Page replacement.
    pub fn from_static(bytes: &'static [u8]) -> Self {
        Self(Arc::new(Backing::Static(bytes)))
    }

    pub fn is_mapped(&self) -> bool {
        match &*self.0 {
            Backing::Platform(_) | Backing::Owned(_) | Backing::Decoded(_) | Backing::Static(_) => false,
            Backing::Selected { bytes, .. } => bytes.is_mapped(),
            Backing::Mapped(_) => true,
        }
    }

    /// Retain immutable external storage through the last font, blob or strike.
    ///
    /// # Safety
    /// Every call to the owner's AsRef must return the same byte range,
    /// valid and unmodified until the owner is dropped on any thread.
    pub unsafe fn from_mapping(owner: impl AsRef<[u8]> + Send + Sync + 'static) -> Self {
        Self(Arc::new(Backing::Mapped(Box::new(owner))))
    }
}

impl Deref for SharedFontBytes {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        match &*self.0 {
            Backing::Platform(_) => &[],
            Backing::Owned(bytes) => bytes,
            Backing::Decoded(bytes) => bytes,
            Backing::Static(bytes) => bytes,
            Backing::Selected { bytes, .. } => bytes,
            Backing::Mapped(mapping) => mapping.as_ref().as_ref(),
        }
    }
}

impl AsRef<[u8]> for SharedFontBytes {
    fn as_ref(&self) -> &[u8] {
        self
    }
}

impl PartialEq for SharedFontBytes {
    fn eq(&self, other: &Self) -> bool {
        Self::ptr_eq(self, other)
            || (self.platform_font().is_none() && other.platform_font().is_none() && **self == **other)
    }
}
impl Eq for SharedFontBytes {}

impl fmt::Debug for SharedFontBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SharedFontBytes")
            .field("len", &self.len())
            .field("mapped", &self.is_mapped())
            .finish()
    }
}

impl Default for SharedFontBytes {
    fn default() -> Self {
        Arc::<[u8]>::default().into()
    }
}
impl From<Arc<[u8]>> for SharedFontBytes {
    fn from(bytes: Arc<[u8]>) -> Self {
        Self(Arc::new(Backing::Owned(bytes)))
    }
}
impl From<Vec<u8>> for SharedFontBytes {
    fn from(bytes: Vec<u8>) -> Self {
        Arc::<[u8]>::from(bytes).into()
    }
}
impl From<&[u8]> for SharedFontBytes {
    fn from(bytes: &[u8]) -> Self {
        Arc::<[u8]>::from(bytes).into()
    }
}
impl<const N: usize> From<&[u8; N]> for SharedFontBytes {
    fn from(bytes: &[u8; N]) -> Self {
        bytes.as_slice().into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn decoded_storage_follows_the_last_selected_face() {
        let owner = memory_allocator::MemoryAllocator::new("DecodedFonts");
        let mut input = Vec::with_capacity(256);
        input.extend_from_slice(b"font");
        assert!(input.capacity() > input.len());
        let bytes = SharedFontBytes::from_decoded(input, &owner);
        let face = bytes.with_platform_typeface(0, 1u32);
        assert!(SharedFontBytes::ptr_eq(&bytes, &face));
        drop(bytes);
        assert_eq!(owner.stats().unwrap().live_bytes, b"font".len());
        assert_eq!(face.as_ref(), b"font");
        drop(face);
        assert_eq!(owner.stats().unwrap().live_bytes, 0);
    }

    #[test]
    fn owned_storage_shares_without_copying_and_compares_content() {
        let bytes: Arc<[u8]> = b"font bytes".as_slice().into();
        let a = SharedFontBytes::from(bytes.clone());
        let b = SharedFontBytes::from(bytes);
        assert!(SharedFontBytes::ptr_eq(&a, &b));
        assert_eq!(a.as_ptr(), b.as_ptr());
        assert_eq!(a.storage_identity(), b.storage_identity());
        assert!(a == SharedFontBytes::from(b"font bytes"));
        assert!(a != SharedFontBytes::from(b"other font"));
        assert!(!a.is_mapped());
        assert!(SharedFontBytes::default().is_empty());
    }

    #[test]
    fn opaque_platform_faces_have_distinct_cache_identities_without_file_bytes() {
        struct PlatformFace;
        impl PlatformFont for PlatformFace {
            fn family(&self) -> &str {
                "sans-serif"
            }
            fn glyph(&self, _: u32) -> u16 {
                0
            }
        }
        let a = SharedFontBytes::from_platform(Arc::new(PlatformFace));
        let b = SharedFontBytes::from_platform(Arc::new(PlatformFace));
        assert!(a.is_empty() && b.is_empty());
        assert_ne!(a.storage_identity(), b.storage_identity());
        let selected = a.with_platform_typeface(0, ());
        assert_eq!(a.storage_identity(), selected.storage_identity());
    }

    #[test]
    fn platform_typeface_is_scoped_to_the_opened_collection_face() {
        struct Typeface(u32);
        let file = SharedFontBytes::from(b"collection");
        let a = file.with_platform_typeface_and_positioning(1, Typeface(42), Some(false));
        let b = a.with_platform_typeface(2, Typeface(99));
        assert_eq!(a.subpixel_positioning(1), Some(false));
        assert_eq!(a.subpixel_positioning(2), None);
        assert_eq!(b.subpixel_positioning(2), None);
        assert!(SharedFontBytes::ptr_eq(&file, &b));
        assert_eq!(a.as_ptr(), b.as_ptr());
        assert!(file.platform_typeface::<Typeface>(1).is_none());
        assert_eq!(a.platform_typeface::<Typeface>(1).unwrap().0, 42);
        assert!(a.platform_typeface::<Typeface>(2).is_none());
        assert!(b.platform_typeface::<Typeface>(1).is_none());
        assert_eq!(b.platform_typeface::<Typeface>(2).unwrap().0, 99);
    }

    #[test]
    fn static_storage_preserves_identity_without_copying() {
        static FONT: &[u8] = b"embedded font bytes";
        let a = SharedFontBytes::from_static(FONT);
        let b = SharedFontBytes::from_static(FONT);
        assert!(SharedFontBytes::ptr_eq(&a, &b));
        assert_eq!(a.storage_identity(), b.storage_identity());
        assert_eq!(a.as_ptr(), FONT.as_ptr());
        assert_eq!(b.as_ptr(), FONT.as_ptr());
        assert!(!a.is_mapped());
    }
}
