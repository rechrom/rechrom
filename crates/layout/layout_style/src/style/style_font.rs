//! Blink FontBuilder produces the description during cascade. Only the
//! resident layout style carries a Font selected from the document cache.
//! Both variants are shared heap edges, including across inherited copies.
use font_contracts::{description::FontDescription, IStyleFont};
use foundation::{MakeGarbageCollected, Member, Traceable, ValuesEquivalent, Visitor};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum StyleFont {
    Description(Member<FontDescription>),
    Bound(Member<dyn IStyleFont>),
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
            Self::Bound(font) => {
                unsafe { font.GetNonNull().unwrap().as_ref() }.GetFontDescription()
            }
        }
    }

    #[inline]
    pub(super) fn Binding(&self) -> Member<dyn IStyleFont> {
        match self {
            Self::Description(_) => Member::default(),
            Self::Bound(font) => *font,
        }
    }

    #[inline]
    pub(super) fn BoundFont(&self) -> Option<&dyn IStyleFont> {
        Some(unsafe { self.Binding().GetNonNull()?.as_ref() })
    }

    // Match Font::operator==, including a selected font with no primary
    // face. Description identity alone cannot distinguish two loaded faces.
    pub(super) fn Equivalent(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Description(a), Self::Description(b)) => ValuesEquivalent(a, b),
            (Self::Bound(a), Self::Bound(b)) => ValuesEquivalent(a, b),
            (Self::Description(d), Self::Bound(f)) | (Self::Bound(f), Self::Description(d)) => {
                let font = unsafe { f.GetNonNull().unwrap().as_ref() };
                font.PrimaryMetrics().is_none() && font.GetFontDescription() == unsafe { &*d.Get() }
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
