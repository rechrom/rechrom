//! Blink FontBuilder produces the description during cascade. Only the
//! resident layout style carries a Font selected from the document cache.
//! Both variants are shared heap edges, including across inherited copies.
use font_engine::description::{Font, FontDescription};
use foundation::{MakeGarbageCollected, Member, Traceable, ValuesEquivalent, Visitor};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum StyleFont {
    Description(Member<FontDescription>),
    Bound(Member<Font>),
}

impl StyleFont {
    pub(super) fn new(description: FontDescription) -> Self {
        Self::Description(Member::from_ptr(MakeGarbageCollected(description)))
    }

    #[inline]
    pub(super) fn DescriptionRef(&self) -> &FontDescription {
        // Both edges are non-null and traced by the inherited data.
        match self {
            Self::Description(description) => unsafe { &*description.Get() },
            Self::Bound(font) => unsafe { &*font.Get() }.GetFontDescription(),
        }
    }

    #[inline]
    pub(super) fn BoundFont(&self) -> *mut Font {
        match self {
            Self::Description(_) => std::ptr::null_mut(),
            Self::Bound(font) => font.Get(),
        }
    }

    // Match Font::operator==, including a selected font with no primary
    // face. Description identity alone cannot distinguish two loaded faces.
    pub(super) fn Equivalent(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Description(a), Self::Description(b)) => ValuesEquivalent(a, b),
            (Self::Bound(a), Self::Bound(b)) => ValuesEquivalent(a, b),
            (Self::Description(d), Self::Bound(f)) | (Self::Bound(f), Self::Description(d)) => {
                let font = unsafe { &*f.Get() };
                font.PrimaryFont().is_null() && font.GetFontDescription() == unsafe { &*d.Get() }
            }
        }
    }
}

impl Traceable for StyleFont {
    fn Trace(&self, visitor: &mut Visitor<'_>) {
        match self {
            Self::Description(description) => visitor.Trace(description),
            Self::Bound(font) => visitor.Trace(font),
        }
    }
}
