//! Shared face resource. A platform strike can own a character map without
//! exposing its file. Such handles compare by identity, never by empty slices.
use std::{fmt, ops::Deref, sync::Arc};

#[derive(Clone)]
pub struct SharedFontBytes(Arc<Backing>);

/// A platform face with stable glyph indices for the lifetime of its strikes.
/// As for SkTypeface, zero means missing. Glyphs are shared across sizes.
pub trait PlatformFont: Send + Sync {
    fn family(&self) -> &str;
    fn glyph(&self, scalar: u32) -> u16;
}

enum Backing {
    Platform(Arc<dyn PlatformFont>),
    Selected(SharedFontBytes, u32, Box<dyn std::any::Any + Send + Sync>),
    Owned(Arc<[u8]>),
    Static(&'static [u8]),
    Mapped(Box<dyn AsRef<[u8]> + Send + Sync>),
}

impl SharedFontBytes {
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
        Self(Arc::new(Backing::Selected(
            self.storage().clone(),
            index,
            Box::new(face),
        )))
    }

    pub fn platform_typeface<T: 'static>(&self, index: u32) -> Option<&T> {
        match &*self.0 {
            Backing::Selected(_, i, face) if *i == index => face.downcast_ref(),
            _ => None,
        }
    }

    fn storage(&self) -> &Self {
        match &*self.0 {
            Backing::Selected(bytes, ..) => bytes,
            _ => self,
        }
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
            Backing::Platform(_) | Backing::Owned(_) | Backing::Static(_) => false,
            Backing::Selected(bytes, ..) => bytes.is_mapped(),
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
            Backing::Static(bytes) => bytes,
            Backing::Selected(bytes, ..) => bytes,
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
    fn owned_storage_shares_without_copying_and_compares_content() {
        let bytes: Arc<[u8]> = b"font bytes".as_slice().into();
        let a = SharedFontBytes::from(bytes.clone());
        let b = SharedFontBytes::from(bytes);
        assert!(SharedFontBytes::ptr_eq(&a, &b));
        assert_eq!(a.as_ptr(), b.as_ptr());
        assert!(a == SharedFontBytes::from(b"font bytes"));
        assert!(a != SharedFontBytes::from(b"other font"));
        assert!(!a.is_mapped());
        assert!(SharedFontBytes::default().is_empty());
    }

    #[test]
    fn platform_typeface_is_scoped_to_the_opened_collection_face() {
        struct Typeface(u32);
        let file = SharedFontBytes::from(b"collection");
        let a = file.with_platform_typeface(1, Typeface(42));
        let b = a.with_platform_typeface(2, Typeface(99));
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
        assert_eq!(a.as_ptr(), FONT.as_ptr());
        assert_eq!(b.as_ptr(), FONT.as_ptr());
        assert!(!a.is_mapped());
    }
}
