// C++: foundation/blink_base/wtf/text/wtf_string.h/.cc.
// This is the owning UTF-16 and null/empty value boundary. Call surfaces that
// depend on StringImpl, CString, and the rest of WTF String remain separate.
use memory_allocator::{AllocatedString, MemoryAllocator};
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

// WTF::String and its views keep a single pointer to their StringImpl.
// The immutable units already retain the exact allocator used for this Arc,
// so storing a second allocator handle in every string and view is redundant.
// Each SharedStorage owns one strong reference. No weak links escape.
pub(crate) struct SharedStorage(std::ptr::NonNull<BlinkStringStorage>);

impl SharedStorage {
    fn new(storage: BlinkStringStorage) -> Self {
        let owner = storage.allocator().clone();
        let (ptr, _) = Arc::into_raw_with_allocator(Arc::new_in(storage, owner));
        Self(std::ptr::NonNull::new(ptr.cast_mut()).expect("Arc is non-null"))
    }
}

impl Deref for SharedStorage {
    type Target = BlinkStringStorage;
    fn deref(&self) -> &Self::Target {
        // SAFETY: this handle keeps the backing alive and only lends it immutably.
        unsafe { self.0.as_ref() }
    }
}

impl Clone for SharedStorage {
    fn clone(&self) -> Self {
        // SAFETY: self owns a live count and the units' allocator is unchanged.
        unsafe { Arc::increment_strong_count_in(self.0.as_ptr(), self.allocator()) };
        Self(self.0)
    }
}

impl Drop for SharedStorage {
    fn drop(&mut self) {
        // SAFETY: release exactly this count using a clone that outlives the
        // units even if this is the last reference and their owner is dropped.
        let owner = self.allocator().clone();
        unsafe { Arc::decrement_strong_count_in(self.0.as_ptr(), owner) };
    }
}

impl fmt::Debug for SharedStorage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.deref().fmt(f)
    }
}

// SAFETY: SharedStorage has the same shared access and atomic lifetime as Arc.
unsafe impl Send for SharedStorage where BlinkStringStorage: Send + Sync {}
unsafe impl Sync for SharedStorage where BlinkStringStorage: Send + Sync {}

#[derive(Debug)]
pub(crate) struct BlinkStringStorage {
    pub(crate) units: Box<[u16], MemoryAllocator>,
    width: Width,
    projection: AllocatedString,
}

#[derive(Debug)]
enum Width {
    Utf16,
    // ASCII can lend its UTF-8 bytes directly as the 8-bit span.
    Ascii,
    Latin1(Box<[u8], MemoryAllocator>),
}

impl BlinkStringStorage {
    pub(crate) fn latin1(&self) -> Option<&[u8]> {
        match &self.width {
            Width::Utf16 => None,
            Width::Ascii => Some(self.projection.as_bytes()),
            Width::Latin1(bytes) => Some(bytes),
        }
    }

    pub(crate) fn allocator(&self) -> &MemoryAllocator {
        Box::allocator(&self.units)
    }

    fn empty(eight_bit: bool) -> SharedStorage {
        static EMPTY_8: OnceLock<SharedStorage> = OnceLock::new();
        static EMPTY_16: OnceLock<SharedStorage> = OnceLock::new();
        let empty = if eight_bit { &EMPTY_8 } else { &EMPTY_16 };
        empty
            .get_or_init(|| {
                SharedStorage::new(Self {
                    units: Vec::new_in(MemoryAllocator::default()).into_boxed_slice(),
                    width: if eight_bit {
                        Width::Ascii
                    } else {
                        Width::Utf16
                    },
                    projection: AllocatedString::copy_in("", &Default::default()),
                })
            })
            .clone()
    }
}

// cpp: foundation/blink_base/wtf/text/wtf_string.h:54-55,211-215
#[derive(Clone, Debug)]
pub struct BlinkString {
    // A null C++ String has no StringImpl; an empty String owns a zero-length
    // StringImpl. Option<SharedStorage> is pointer-sized and preserves that distinction.
    storage: Option<SharedStorage>,
}

impl Default for BlinkString {
    fn default() -> Self {
        Self { storage: None }
    }
}

impl PartialEq for BlinkString {
    fn eq(&self, other: &Self) -> bool {
        match (&self.storage, &other.storage) {
            (None, None) => true,
            (Some(left), Some(right)) => left.units == right.units,
            _ => false,
        }
    }
}

impl Eq for BlinkString {}

impl Hash for BlinkString {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.storage.is_some().hash(state);
        if let Some(storage) = &self.storage {
            storage.units.hash(state);
        }
    }
}

#[allow(non_snake_case)]
impl BlinkString {
    // Source: wtf_string.h:534-536; string_impl.cc:375-382.
    pub fn ContainsOnlyWhitespaceOrEmpty(&self) -> bool {
        self.Span16()
            .unwrap_or_default()
            .iter()
            .all(|&ch| ch == 0x20 || (0x09..=0x0d).contains(&ch))
    }
    // Source: wtf_string.cc:210-214; string_impl.cc:634-692. This overload
    // uses the source's default kStripExtraWhiteSpace behavior.
    pub fn SimplifyWhiteSpace(&self) -> Self {
        let Some(from) = self.Span16() else {
            return Self::default();
        };
        let mut to = Vec::with_capacity(from.len());
        let mut changed_to_space = false;
        let mut i = 0;
        loop {
            while i < from.len() && crate::unicode::IsSpaceOrNewline(from[i]) {
                if from[i] != 0x20 {
                    changed_to_space = true;
                }
                i += 1;
            }
            while i < from.len() && !crate::unicode::IsSpaceOrNewline(from[i]) {
                to.push(from[i]);
                i += 1;
            }
            if i < from.len() {
                to.push(0x20);
            } else {
                break;
            }
        }
        if to.last() == Some(&0x20) {
            to.pop();
        }
        if to.len() == from.len() && !changed_to_space {
            self.clone()
        } else if self.Is8Bit() {
            Self::from_latin1_in(
                &to.into_iter().map(|ch| ch as u8).collect::<Vec<_>>(),
                &self.allocator(),
            )
        } else {
            Self::from_utf16_in(&to, &self.allocator())
        }
    }
    pub fn new() -> Self {
        Self::default()
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.h:151-158
    pub fn from_utf16(units: &[u16]) -> Self {
        Self::from_utf16_in(units, &MemoryAllocator::default())
    }

    pub fn from_utf16_in(units: &[u16], owner: &MemoryAllocator) -> Self {
        let storage = if units.is_empty() && !owner.is_enabled() {
            BlinkStringStorage::empty(false)
        } else {
            let projection = std::string::String::from_utf16_lossy(units);
            SharedStorage::new(BlinkStringStorage {
                units: units.to_vec_in(owner.clone()).into_boxed_slice(),
                width: Width::Utf16,
                projection: AllocatedString::new_in(
                    projection.into_boxed_str().into_string(),
                    owner,
                ),
            })
        };
        Self {
            storage: Some(storage),
        }
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.h:168-170
    // cpp: foundation/blink_base/wtf/text/wtf_string.cc:70-71
    pub fn from_latin1(bytes: &[u8]) -> Self {
        Self::from_latin1_in(bytes, &MemoryAllocator::default())
    }

    pub fn from_latin1_in(bytes: &[u8], owner: &MemoryAllocator) -> Self {
        let storage = if bytes.is_empty() && !owner.is_enabled() {
            BlinkStringStorage::empty(true)
        } else {
            let mut units = Vec::with_capacity_in(bytes.len(), owner.clone());
            units.extend(bytes.iter().copied().map(u16::from));
            let (width, projection) = if bytes.is_ascii() {
                let text = std::str::from_utf8(bytes).expect("ASCII is valid UTF-8");
                (Width::Ascii, AllocatedString::copy_in(text, owner))
            } else {
                let projection: std::string::String =
                    bytes.iter().copied().map(char::from).collect();
                (
                    Width::Latin1(bytes.to_vec_in(owner.clone()).into_boxed_slice()),
                    AllocatedString::new_in(projection.into_boxed_str().into_string(), owner),
                )
            };
            SharedStorage::new(BlinkStringStorage {
                units: units.into_boxed_slice(),
                width,
                projection,
            })
        };
        Self {
            storage: Some(storage),
        }
    }

    pub fn allocator(&self) -> MemoryAllocator {
        self.storage
            .as_ref()
            .map(|s| s.allocator().clone())
            .unwrap_or_default()
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.cc:321-333
    pub fn Make8BitFrom16BitSource(source: &[u16]) -> Self {
        Self::from_latin1(&source.iter().map(|&unit| unit as u8).collect::<Vec<_>>())
    }

    // cpp: foundation/blink_base/wtf/text/string_impl.cc:350-370
    pub fn Create8BitIfPossible(source: &[u16]) -> Self {
        Self::create_narrowest_in(source, &MemoryAllocator::default())
    }

    pub fn create_narrowest_in(source: &[u16], owner: &MemoryAllocator) -> Self {
        if source.iter().all(|&unit| unit <= 0xff) {
            Self::from_latin1_in(
                &source.iter().map(|&unit| unit as u8).collect::<Vec<_>>(),
                owner,
            )
        } else {
            Self::from_utf16_in(source, owner)
        }
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.h:208-215
    pub fn length(&self) -> u32 {
        self.storage
            .as_ref()
            .map_or(0, |storage| storage.units.len() as u32)
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.h:225-231
    // Source String::operator[] returns zero for null/out-of-range indices,
    // including indices produced by unsigned wraparound before offset zero.
    pub fn CodeUnitAt(&self, index: u32) -> u16 {
        self.storage
            .as_ref()
            .and_then(|storage| storage.units.get(index as usize))
            .copied()
            .unwrap_or(0)
    }

    pub fn empty(&self) -> bool {
        self.length() == 0
    }

    pub fn IsNull(&self) -> bool {
        self.storage.is_none()
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.h:321-321,329-334
    pub fn Is8Bit(&self) -> bool {
        self.storage
            .as_ref()
            .is_some_and(|storage| storage.latin1().is_some())
    }

    pub fn Span8(&self) -> Option<&[u8]> {
        self.storage.as_ref().and_then(|storage| storage.latin1())
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.h:84-90
    // cpp: foundation/blink_base/wtf/text/wtf_string.cc:348-371
    pub fn FromUtf8(bytes: &[u8]) -> Self {
        Self::FromUtf8In(bytes, &MemoryAllocator::default())
    }

    pub fn FromUtf8In(bytes: &[u8], owner: &MemoryAllocator) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) if text.is_ascii() => Self::from_latin1_in(bytes, owner),
            Ok(text) => Self::from_utf16_in(&text.encode_utf16().collect::<Vec<_>>(), owner),
            Err(_) => Self::default(),
        }
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.h:338-342
    // This also exposes the code-unit projection of an 8-bit string until
    // every Rust consumer can select Span8/Span16 like the C++ source.
    pub fn Span16(&self) -> Option<&[u16]> {
        self.storage.as_ref().map(|storage| storage.units.as_ref())
    }

    // StringView retains the same StringImpl lifetime in Rust. Creating a
    // range must share storage rather than copy the whole source first.
    pub(crate) fn SharedViewStorage(&self) -> Option<SharedStorage> {
        self.storage.clone()
    }

    pub fn Utf8(&self) -> std::string::String {
        self.as_str().to_string()
    }

    /// Unicode default case folding, matching WTF String::FoldCase.
    /// Work on UTF-16 directly so embedded NULs and unpaired surrogates survive.
    pub fn FoldCase(&self) -> Self {
        if self.empty() {
            return self.clone();
        }
        let source = self.Span16().expect("nonempty string has code units");
        let source_length = i32::try_from(source.len()).expect("ICU string length overflow");
        let mut status = 0;
        // SAFETY: preflighting permits a null destination with zero capacity;
        // source is valid for the explicit number of UTF-16 code units.
        let required = unsafe {
            icu_text::ubidi_ffi::u_strFoldCase(
                std::ptr::null_mut(),
                0,
                source.as_ptr(),
                source_length,
                0, // U_FOLD_CASE_DEFAULT, independent of the current locale.
                &mut status,
            )
        };
        // U_BUFFER_OVERFLOW_ERROR is the expected preflight result.
        assert!(
            status <= 0 || status == 15,
            "ICU case-fold preflight: {status}"
        );
        let mut output = vec![0; usize::try_from(required).expect("ICU case-fold length")];
        status = 0;
        // SAFETY: output has the capacity returned by preflighting the same
        // source/options. ICU writes at most that many code units.
        let written = unsafe {
            icu_text::ubidi_ffi::u_strFoldCase(
                output.as_mut_ptr(),
                required,
                source.as_ptr(),
                source_length,
                0,
                &mut status,
            )
        };
        assert!(status <= 0, "ICU case folding: {status}");
        assert_eq!(written, required);
        Self::create_narrowest_in(&output, &self.allocator())
    }

    /// WTF String::DeprecatedLower / CaseMap::FastToLowerInvariant. ICU's
    /// root locale preserves the source contextual and expanding mappings.
    pub fn DeprecatedLower(&self) -> Self {
        if self.empty() {
            return self.clone();
        }
        let source = self.Span16().expect("nonempty string has code units");
        let length = i32::try_from(source.len()).expect("ICU string length overflow");
        let mut status = 0;
        // SAFETY: explicit UTF-16 length, root locale and ICU preflight ABI.
        let required = unsafe {
            icu_text::ubidi_ffi::u_strToLower(
                std::ptr::null_mut(),
                0,
                source.as_ptr(),
                length,
                c"".as_ptr(),
                &mut status,
            )
        };
        assert!(
            status <= 0 || status == 15,
            "ICU lowercase preflight: {status}"
        );
        let mut output = vec![0; usize::try_from(required).expect("ICU lowercase length")];
        status = 0;
        // SAFETY: destination capacity was obtained for these exact inputs.
        let written = unsafe {
            icu_text::ubidi_ffi::u_strToLower(
                output.as_mut_ptr(),
                required,
                source.as_ptr(),
                length,
                c"".as_ptr(),
                &mut status,
            )
        };
        assert!(status <= 0, "ICU lowercase: {status}");
        assert_eq!(written, required);
        Self::create_narrowest_in(&output, &self.allocator())
    }

    /// StringImpl's UTF-16 DeprecatedEqualIgnoringCase first compares lengths,
    /// then calls ICU umemcasecmp; lowercasing both strings is not equivalent.
    pub fn DeprecatedEqualIgnoringCase(&self, other: &Self) -> bool {
        let first = self.Span16().unwrap_or_default();
        let second = other.Span16().unwrap_or_default();
        if first.len() != second.len() {
            return false;
        }
        let length = i32::try_from(first.len()).expect("ICU string length overflow");
        // SAFETY: both borrowed UTF-16 spans have the explicit same length.
        unsafe { icu_text::ubidi_ffi::u_memcasecmp(first.as_ptr(), second.as_ptr(), length, 0) == 0 }
    }

    pub fn as_str(&self) -> &str {
        self.storage
            .as_ref()
            .map_or("", |storage| &*storage.projection)
    }

    /// Append one Unicode scalar to this same UTF-16 String owner. Existing
    /// code units (including unpaired surrogates) never pass through UTF-8.
    pub fn push(&mut self, value: char) {
        let mut encoded = [0u16; 2];
        let appended = value.encode_utf16(&mut encoded);
        let mut units = self.Span16().unwrap_or_default().to_vec();
        units.extend_from_slice(appended);
        *self = Self::from_utf16_in(&units, &self.allocator());
    }
    pub fn push_str(&mut self, value: &str) {
        let mut units = self.Span16().unwrap_or_default().to_vec();
        units.extend(value.encode_utf16());
        *self = Self::from_utf16_in(&units, &self.allocator());
    }

    pub fn push_string(&mut self, value: &Self) {
        let mut units = self.Span16().unwrap_or_default().to_vec();
        units.extend(value.Span16().unwrap_or_default());
        *self = Self::from_utf16_in(&units, &self.allocator());
    }

    pub fn Number(value: impl fmt::Display) -> Self {
        Self::FromUtf8(value.to_string().as_bytes())
    }

    // cpp: foundation/blink_base/wtf/text/wtf_string.cc:380-382
    pub fn EncodeForDebugging(&self) -> Self {
        crate::StringView::from(self).EncodeForDebugging()
    }
}

// cpp: foundation/blink_base/wtf/text/wtf_string.h:166-180
// Inline shaping selects the same storage-width branch as StringImpl.
// cpp: foundation/blink_base/wtf/text/wtf_string.h:321-321
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
pub extern "Rust" fn StringIs8BitForInline(text: &BlinkString) -> bool {
    text.Is8Bit()
}

impl From<&str> for BlinkString {
    fn from(value: &str) -> Self {
        // The C++ char* constructor interprets bytes as Latin-1.
        Self::from_latin1(value.as_bytes())
    }
}

impl Deref for BlinkString {
    type Target = str;
    fn deref(&self) -> &Self::Target {
        self.as_str()
    }
}

impl AsRef<str> for BlinkString {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for BlinkString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Write for BlinkString {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

impl From<std::string::String> for BlinkString {
    fn from(value: std::string::String) -> Self {
        Self::from(value.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_empty_and_utf16_lengths_remain_distinct() {
        let null = BlinkString::default();
        let empty = BlinkString::from("");
        let text = BlinkString::FromUtf8("a😀b".as_bytes());
        assert!(null.IsNull() && null.empty());
        assert!(!empty.IsNull() && empty.empty());
        assert_ne!(null, empty);
        assert_eq!(text.length(), 4);
        assert_eq!(text.Span16(), Some(&[0x61, 0xd83d, 0xde00, 0x62][..]));
    }

    #[test]
    fn invalid_utf8_is_null_but_empty_utf8_is_not() {
        assert!(BlinkString::FromUtf8(&[0xff]).IsNull());
        assert!(!BlinkString::FromUtf8(b"").IsNull());
    }

    #[test]
    fn full_case_folding_expands_and_is_locale_independent() {
        let text = BlinkString::FromUtf8("Straße Σςσ İI 𐐀 ﬃ".as_bytes());
        assert_eq!(text.FoldCase().Utf8(), "strasse σσσ i\u{307}i 𐐨 ffi");
    }

    #[test]
    fn case_folding_preserves_null_empty_and_non_scalar_code_units() {
        assert!(BlinkString::default().FoldCase().IsNull());
        assert_eq!(BlinkString::from("").FoldCase(), BlinkString::from(""));
        let units = [0xd800, b'A' as u16, 0, 0xdc00, b'Z' as u16];
        let folded = BlinkString::from_utf16(&units).FoldCase();
        assert_eq!(folded.Span16(), Some(&[0xd800, 0x61, 0, 0xdc00, 0x7a][..]));
    }
}
