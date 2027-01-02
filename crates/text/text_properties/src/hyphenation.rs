// C++: third_party/blink/renderer/platform/text/hyphenation.h/.cc (Chromium
// 6c1d401fcca5e1b0030563a90c2f2bba168e0c15). Chromium's platform subclasses
// (HyphenationMinikin, HyphenationCF) answer the pure virtual
// LastHyphenLocation from a platform dictionary; here the embedder supplies
// that dictionary as a HyphenationProvider, and one Hyphenation serves one
// locale. Initialize and ShouldHyphenateWord remain unconnected.
use foundation::{String, WtfSizeT};
use std::cell::Cell;
use std::sync::Arc;

// Kept: embedder service. The platform hyphenation dictionary
// (hyphenation.h:26-31 LastHyphenLocation, implemented per platform in
// Chromium) is supplied by the embedding through the layout input.
#[allow(non_snake_case)]
pub trait HyphenationProvider {
    fn LastHyphenLocation(&self, locale: &str, word: &[u16], before_index: usize) -> usize;
}

// cpp: third_party/blink/renderer/platform/text/hyphenation.h:24-71
pub struct Hyphenation {
    provider_: Arc<dyn HyphenationProvider>,
    locale_: std::string::String,
    // The source mutates limits on a ref-counted dictionary. Cell preserves
    // that shared ownership without fabricating a mutable reference to Arc data.
    min_word_length_: Cell<WtfSizeT>,
    min_prefix_length_: Cell<WtfSizeT>,
    min_suffix_length_: Cell<WtfSizeT>,
    hyphenate_capitalized_word_: bool,
}

#[allow(non_snake_case)]
impl Hyphenation {
    pub const kDefaultMinPrefixLength: WtfSizeT = 2;
    pub const kDefaultMinSuffixLength: WtfSizeT = 2;
    pub const kDefaultMinWordLength: WtfSizeT = 5;

    /// The platform dictionary for `locale`, as
    /// Hyphenation::PlatformGetHyphenation creates it.
    pub fn new(provider: Arc<dyn HyphenationProvider>, locale: std::string::String) -> Self {
        Self {
            provider_: provider,
            locale_: locale,
            min_word_length_: Cell::new(Self::kDefaultMinWordLength),
            min_prefix_length_: Cell::new(Self::kDefaultMinPrefixLength),
            min_suffix_length_: Cell::new(Self::kDefaultMinSuffixLength),
            hyphenate_capitalized_word_: false,
        }
    }

    // cpp: third_party/blink/renderer/platform/text/hyphenation.h:28-29
    // The provider's answer is a UTF-16 boundary strictly before
    // `before_index` (or 0 for none); anything else is a host bug.
    #[inline(never)]
    pub fn LastHyphenLocation(&self, word: &String, before_index: WtfSizeT) -> WtfSizeT {
        let characters: Vec<u16> = word.encode_utf16().collect();
        let result =
            self.provider_
                .LastHyphenLocation(&self.locale_, &characters, before_index as usize);
        if result > characters.len() || (result != 0 && result >= before_index as usize) {
            panic!("HyphenationProvider returned an invalid UTF-16 boundary");
        }
        result as WtfSizeT
    }

    // cpp: third_party/blink/renderer/platform/text/hyphenation.cc:11-22
    pub fn FirstHyphenLocation(&self, word: &String, after_index: WtfSizeT) -> WtfSizeT {
        let mut first = 0;
        let mut before = word.encode_utf16().count() as WtfSizeT;
        while before > after_index {
            let location = self.LastHyphenLocation(word, before);
            if location == 0 || location <= after_index {
                break;
            }
            first = location;
            before = location;
        }
        first
    }

    // cpp: third_party/blink/renderer/platform/text/hyphenation.cc:25-35
    pub fn HyphenLocations(&self, word: &String) -> Vec<WtfSizeT> {
        let mut locations = Vec::with_capacity(8);
        let mut before = word.encode_utf16().count() as WtfSizeT;
        while before != 0 {
            let location = self.LastHyphenLocation(word, before);
            if location == 0 || location >= before {
                break;
            }
            locations.push(location);
            before = location;
        }
        locations
    }

    // cpp: third_party/blink/renderer/platform/text/hyphenation.h:40-43
    pub fn MinPrefixLength(&self) -> WtfSizeT {
        self.min_prefix_length_.get()
    }
    pub fn MinSuffixLength(&self) -> WtfSizeT {
        self.min_suffix_length_.get()
    }
    pub fn MinWordLength(&self) -> WtfSizeT {
        self.min_word_length_.get()
    }

    // cpp: third_party/blink/renderer/platform/text/hyphenation.cc:38-49
    pub fn SetLimits(
        &self,
        min_prefix_length: WtfSizeT,
        min_suffix_length: WtfSizeT,
        min_word_length: WtfSizeT,
    ) {
        let min_prefix_length = if min_prefix_length != 0 {
            min_prefix_length
        } else {
            Self::kDefaultMinPrefixLength
        };
        let min_suffix_length = if min_suffix_length != 0 {
            min_suffix_length
        } else {
            Self::kDefaultMinSuffixLength
        };
        let min_word_length = if min_word_length != 0 {
            min_word_length
        } else {
            Self::kDefaultMinWordLength
        };
        self.min_prefix_length_.set(min_prefix_length);
        self.min_suffix_length_.set(min_suffix_length);
        self.min_word_length_
            .set(min_word_length.max(min_prefix_length.wrapping_add(min_suffix_length)));
    }

    // cpp: third_party/blink/renderer/platform/text/hyphenation.h:47
    pub fn ResetLimits(&self) {
        self.SetLimits(0, 0, 0);
    }
}
