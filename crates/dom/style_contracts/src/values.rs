//! Shared node facts, parsed attributes and control settings.
pub use crate::dirty_flags::{StyleChangeType, StyleDirtyFlags};
pub use crate::resolved_style::*;
use crate::Element;
use layout_style::style::{computed_style::ComputedStyle, computed_style_constants::PseudoId};
use memory_allocator::MemoryAllocator;
use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
};
use style_values::CSSValueID;

pub fn AllocateArenaId() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT_ARENA_ID: AtomicU64 = AtomicU64::new(1);
    NEXT_ARENA_ID.fetch_add(1, Ordering::Relaxed)
}

pub type SharedUTF16 = Rc<[u16], MemoryAllocator>;
pub fn ShareUTF16(units: &[u16], owner: &MemoryAllocator) -> SharedUTF16 {
    let mut owned = Rc::<[u16], _>::new_uninit_slice_in(units.len(), owner.clone());
    Rc::get_mut(&mut owned).unwrap().write_copy_of_slice(units);
    // SAFETY: the copy above initializes the entire unique slice.
    unsafe { owned.assume_init() }
}

// cpp: dom/document.h:19-27
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DOMNodeType {
    kDocument,
    kDocumentType,
    kElement,
    kText,
    kComment,
    kProcessingInstruction,
    kDocumentFragment,
}

// cpp: document.h IsHTMLDocument. Document kind is independent of element
// namespace: an XHTML element in an XML document is still not in an HTML
// document for selector matching.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DOMDocumentType {
    kHTML,
    kXML,
    kSVG,
}

// cpp: dom/document.h:29-29
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum DOMNamespace {
    kNone,
    kHTML,
    kSVG,
    kMathML,
}

// cpp: third_party/blink/renderer/core/html/forms/input_type.h:57-92.
// HTMLInputElement owns the normalized type, while callers consume this typed
// state instead of interpreting the content attribute independently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DOMRangeShadowPart {
    Thumb,
    Container,
    Track,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DOMInputType {
    kButton,
    kColor,
    kFile,
    kHidden,
    kImage,
    kNumber,
    kRange,
    kReset,
    kSubmit,
    kRadio,
    kCheckbox,
    kDate,
    kDateTimeLocal,
    kMonth,
    kTime,
    kWeek,
    kEmail,
    kPassword,
    kSearch,
    kTelephone,
    kURL,
    kText,
}

// cpp: third_party/blink/public/web/web_autofill_state.h:10.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DOMAutofillState {
    #[default]
    kNotFilled,
    kPreviewed,
    kAutofilled,
}

impl DOMInputType {
    pub fn FromTypeAttribute(value: Option<&str>) -> Self {
        match value.unwrap_or("").to_ascii_lowercase().as_str() {
            "button" => Self::kButton,
            "color" => Self::kColor,
            "file" => Self::kFile,
            "hidden" => Self::kHidden,
            "image" => Self::kImage,
            "number" => Self::kNumber,
            "range" => Self::kRange,
            "reset" => Self::kReset,
            "submit" => Self::kSubmit,
            "radio" => Self::kRadio,
            "checkbox" => Self::kCheckbox,
            "date" => Self::kDate,
            "datetime-local" => Self::kDateTimeLocal,
            "month" => Self::kMonth,
            "time" => Self::kTime,
            "week" => Self::kWeek,
            "email" => Self::kEmail,
            "password" => Self::kPassword,
            "search" => Self::kSearch,
            "tel" => Self::kTelephone,
            "url" => Self::kURL,
            // The missing-value and invalid-value defaults are both Text.
            _ => Self::kText,
        }
    }

    // cpp: input_type.h:167-169.
    pub fn IsTextFieldInputType(self) -> bool {
        matches!(
            self,
            Self::kEmail
                | Self::kPassword
                | Self::kSearch
                | Self::kTelephone
                | Self::kURL
                | Self::kText
                | Self::kNumber
        )
    }

    // cpp: input_type.cc:937-966 (InputType::IsSteppable's typed switch).
    pub fn IsSteppable(self) -> bool {
        matches!(
            self,
            Self::kDate
                | Self::kDateTimeLocal
                | Self::kMonth
                | Self::kTime
                | Self::kWeek
                | Self::kNumber
                | Self::kRange
        )
    }

    // cpp: input_type.cc:368-371; color_input_type.cc:105-107;
    //      range_input_type.cc:145-147; submit_input_type.cc:61-63.
    pub fn SupportsRequired(self) -> bool {
        !matches!(
            self,
            Self::kButton
                | Self::kColor
                | Self::kHidden
                | Self::kImage
                | Self::kRange
                | Self::kReset
                | Self::kSubmit
        )
    }

    // cpp: base_temporal_input_type.cc:197-199;
    //      text_field_input_type.cc:612-614.
    pub fn SupportsReadOnly(self) -> bool {
        self.IsTextFieldInputType()
            || matches!(
                self,
                Self::kDate | Self::kDateTimeLocal | Self::kMonth | Self::kTime | Self::kWeek
            )
    }

    // cpp: base_text_input_type.cc:142-144; number_input_type.cc:408-410.
    pub fn SupportsPlaceholder(self) -> bool {
        self.IsTextFieldInputType()
    }

    // cpp: input_type.cc:920-922; base_temporal_input_type.cc:201-203;
    //      color_input_type.cc:305-307; range_input_type.cc:396-398;
    //      text_field_input_type.cc:714-716. PasswordInputType overrides the
    //      TextFieldInputType default because exposing saved suggestions would
    //      disclose password values.
    pub fn ShouldRespectListAttribute(self) -> bool {
        (self.IsTextFieldInputType() && self != Self::kPassword)
            || matches!(
                self,
                Self::kColor
                    | Self::kRange
                    | Self::kDate
                    | Self::kDateTimeLocal
                    | Self::kMonth
                    | Self::kTime
                    | Self::kWeek
            )
    }
}

// cpp: third_party/blink/renderer/core/dom/shadow_root.h:45-51.
// The mode is retained by the DOM owner; style only asks whether a root is a
// user-agent root and never reconstructs that fact from attributes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DOMShadowRootMode {
    kOpen,
    kClosed,
    kUserAgent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DOMSlotAssignmentMode {
    kNamed,
    kManual,
}

// cpp: dom/document.h:31-36
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DOMAttribute {
    pub prefix: String,
    pub local_name: String,
    pub namespace_uri: String,
    pub value: String,
}

/// Borrow the canonical WTF-16 units already owned by the atom table.
/// A null atom and an empty atom both project to an empty DOM name part.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DOMQualifiedNameUTF16<'a> {
    pub prefix: &'a [u16],
    pub local_name: &'a [u16],
    pub namespace_uri: &'a [u16],
}
impl<'a> From<&'a foundation::QualifiedName> for DOMQualifiedNameUTF16<'a> {
    fn from(name: &'a foundation::QualifiedName) -> Self {
        Self {
            prefix: name.Prefix().utf16_units().unwrap_or_default(),
            local_name: name.LocalName().utf16_units().unwrap_or_default(),
            namespace_uri: name.NamespaceURI().utf16_units().unwrap_or_default(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct DOMAttributeUTF16 {
    pub name: foundation::QualifiedName,
    pub value: SharedUTF16,
}
impl Default for DOMAttributeUTF16 {
    fn default() -> Self {
        Self::new(
            &DOMAttribute::default(),
            None,
            None,
            &MemoryAllocator::default(),
        )
    }
}
impl PartialEq for DOMAttributeUTF16 {
    fn eq(&self, other: &Self) -> bool {
        self.QualifiedNameUTF16() == other.QualifiedNameUTF16() && self.value == other.value
    }
}
impl Eq for DOMAttributeUTF16 {}
impl DOMAttributeUTF16 {
    pub fn QualifiedNameUTF16(&self) -> DOMQualifiedNameUTF16<'_> {
        (&self.name).into()
    }

    pub fn new(
        attribute: &DOMAttribute,
        name: Option<&foundation::QualifiedName>,
        value: Option<&[u16]>,
        owner: &MemoryAllocator,
    ) -> Self {
        Self {
            name: name.cloned().unwrap_or_else(|| {
                foundation::QualifiedName::new(
                    foundation::AtomicString::from_str(&attribute.prefix),
                    foundation::AtomicString::from_str(&attribute.local_name),
                    foundation::AtomicString::from_str(&attribute.namespace_uri),
                )
            }),
            value: match value {
                Some(units) => ShareUTF16(units, owner),
                None => ShareUTF16(&attribute.value.encode_utf16().collect::<Vec<_>>(), owner),
            },
        }
    }
}

// cpp: third_party/blink/renderer/core/dom/names_map.h:24-55;
//      third_party/blink/renderer/core/dom/names_map.cc:17-242.
//
// Retained parsed form of an Element's `exportparts` attribute. The map is
// owned by PersistentDocument for the lifetime of the element, mirroring the
// NamesMap field in Blink's NodeRareData. Values preserve SpaceSplitString's
// insertion order and uniqueness.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DOMPartNamesMap {
    data: BTreeMap<String, Vec<String>>,
}

impl DOMPartNamesMap {
    fn Add(&mut self, key: String, value: String) {
        let values = self.data.entry(key).or_default();
        if !values.contains(&value) {
            values.push(value);
        }
    }

    pub fn Parse(source: &str) -> Self {
        #[derive(Clone, Copy)]
        enum State {
            PreKey,
            Key,
            PostKey,
            PreValue,
            Value,
            PostValue,
            Error,
        }

        fn is_html_space(character: char) -> bool {
            matches!(character, '\t' | '\n' | '\u{000c}' | '\r' | ' ')
        }

        let characters = source.char_indices().collect::<Vec<_>>();
        let mut result = Self::default();
        let mut state = State::PreKey;
        let mut start = 0usize;
        let mut key = String::new();
        let mut value = String::new();

        for (byte, current) in characters.iter().copied() {
            match state {
                State::PreKey => {
                    if is_html_space(current) || current == ',' {
                        continue;
                    }
                    if current == ':' {
                        state = State::Error;
                        continue;
                    }
                    start = byte;
                    state = State::Key;
                }
                State::Key => {
                    if current == ',' {
                        key = source[start..byte].to_owned();
                        result.Add(key.clone(), key.clone());
                        state = State::PreKey;
                    } else if current == ':' {
                        key = source[start..byte].to_owned();
                        state = State::PreValue;
                    } else if is_html_space(current) {
                        key = source[start..byte].to_owned();
                        state = State::PostKey;
                    }
                }
                State::PostKey => {
                    if current == ',' {
                        result.Add(key.clone(), key.clone());
                        state = State::PreKey;
                    } else if current == ':' {
                        state = State::PreValue;
                    } else if !is_html_space(current) {
                        key.clear();
                        state = State::Error;
                    }
                }
                State::PreValue => {
                    if current == ':' {
                        state = State::Error;
                    } else if current == ',' {
                        state = State::PreKey;
                    } else if !is_html_space(current) {
                        start = byte;
                        state = State::Value;
                    }
                }
                State::Value => {
                    if current == ',' {
                        value = source[start..byte].to_owned();
                        result.Add(key.clone(), value.clone());
                        state = State::PreKey;
                    } else if is_html_space(current) || current == ':' {
                        value = source[start..byte].to_owned();
                        state = State::PostValue;
                    }
                }
                State::PostValue => {
                    if current == ',' {
                        result.Add(key.clone(), value.clone());
                        state = State::PreKey;
                    } else if !is_html_space(current) {
                        state = State::Error;
                    }
                }
                State::Error => {
                    if current == ',' {
                        state = State::PreKey;
                    }
                }
            }
        }

        match state {
            State::Key => {
                key = source[start..].to_owned();
                result.Add(key.clone(), key);
            }
            State::PostKey => result.Add(key.clone(), key),
            State::Value => {
                value = source[start..].to_owned();
                result.Add(key, value);
            }
            State::PostValue => result.Add(key, value),
            State::PreKey | State::PreValue | State::Error => {}
        }
        result
    }

    pub fn Get(&self, name: &str) -> Option<&[String]> {
        self.data.get(name).map(Vec::as_slice)
    }

    pub fn Len(&self) -> usize {
        self.data.len()
    }

    pub fn IsEmpty(&self) -> bool {
        self.data.is_empty()
    }
}

pub fn ElementQualifiedName(namespace: DOMNamespace, name: &str) -> foundation::QualifiedName {
    let namespace_uri = match namespace {
        DOMNamespace::kHTML => "http://www.w3.org/1999/xhtml",
        DOMNamespace::kSVG => "http://www.w3.org/2000/svg",
        DOMNamespace::kMathML => "http://www.w3.org/1998/Math/MathML",
        DOMNamespace::kNone => "",
    };
    foundation::QualifiedName::new(
        foundation::AtomicString::default(),
        foundation::AtomicString::from_str(name),
        if namespace_uri.is_empty() {
            foundation::AtomicString::default()
        } else {
            foundation::AtomicString::from_str(namespace_uri)
        },
    )
}

// cpp: dom/document.h:79-85
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum CompatibilityMode {
    kNoQuirks,
    kLimitedQuirks,
    kQuirks,
}

/// RuntimeEnabledFeatures admission before parser feed. The stable default is
/// the pinned revision's metadata, not an inferred DOM or appearance value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DOMSelectSourceFeatures {
    pub selectedcontent_spec: bool,
    pub selectedcontent_multiple: bool,
    pub selectedcontentelement_attribute: bool,
    pub filterable_select: bool,
    pub customizable_combobox: bool,
    pub appearance_base: bool,
    pub customizable_select_multiple_popup: bool,
    pub input_in_select: bool,
    pub select_autofill_popover_preview: bool,
    pub select_remove_overflow_hidden: bool,
}
impl DOMSelectSourceFeatures {
    // HTMLSelectElement::SupportsBaseAppearanceInternal cc:2324-2337.
    pub fn SupportsSelectAppearance(
        &self,
        appearance: foundation::AppearanceValue,
        multiple_menu_list: bool,
    ) -> bool {
        use foundation::AppearanceValue;
        match appearance {
            AppearanceValue::kBaseSelect => (),
            AppearanceValue::kBase if self.appearance_base => (),
            _ => return false,
        }
        self.customizable_select_multiple_popup || !multiple_menu_list
    }
}

impl Default for DOMSelectSourceFeatures {
    fn default() -> Self {
        Self {
            selectedcontent_spec: true,
            selectedcontent_multiple: false,
            selectedcontentelement_attribute: false,
            filterable_select: false,
            customizable_combobox: false,
            appearance_base: false,
            customizable_select_multiple_popup: false,
            input_in_select: false,
            select_autofill_popover_preview: true,
            select_remove_overflow_hidden: true,
        }
    }
}
/// Native subclasses allocated only by SelectType::CreateShadowSubtree.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DOMSelectUAPartKind {
    MenuListInner,
    Picker,
    AutofillPreview,
}

#[derive(Clone, Copy, Debug)]
pub struct DOMPseudoElementFacts {
    pub pseudo_id: PseudoId,
    pub originating_element: usize,
}
impl DOMPseudoElementFacts {
    /// Source subclass virtuals: scroll_button_pseudo_element.h:26,
    /// scroll_marker_pseudo_element.h:24, interest_button_pseudo_element.h:20.
    pub fn HasActivationBehavior(self) -> bool {
        matches!(
            self.pseudo_id,
            PseudoId::kPseudoIdScrollMarker
                | PseudoId::kPseudoIdInterestButton
                | PseudoId::kPseudoIdScrollButtonBlockStart
                | PseudoId::kPseudoIdScrollButtonInlineStart
                | PseudoId::kPseudoIdScrollButtonInlineEnd
                | PseudoId::kPseudoIdScrollButtonBlockEnd
        )
    }
    pub fn SupportsHitTesting(self) -> bool {
        // The three CSSPseudoElement feature inputs in source744-787 are all
        // stable in runtime_enabled_features.json5:1830-1840,4920-4921.
        matches!(
            self.pseudo_id,
            PseudoId::kPseudoIdBackdrop
                | PseudoId::kPseudoIdBefore
                | PseudoId::kPseudoIdAfter
                | PseudoId::kPseudoIdMarker
                | PseudoId::kPseudoIdInterestButton
                | PseudoId::kPseudoIdOverscrollBackdrop
                | PseudoId::kPseudoIdScrollMarker
                | PseudoId::kPseudoIdScrollMarkerGroupBefore
                | PseudoId::kPseudoIdScrollMarkerGroupAfter
                | PseudoId::kPseudoIdScrollButtonBlockStart
                | PseudoId::kPseudoIdScrollButtonInlineStart
                | PseudoId::kPseudoIdScrollButtonInlineEnd
                | PseudoId::kPseudoIdScrollButtonBlockEnd
                | PseudoId::kPseudoIdViewTransition
                | PseudoId::kPseudoIdViewTransitionGroup
                | PseudoId::kPseudoIdViewTransitionImagePair
                | PseudoId::kPseudoIdViewTransitionOld
                | PseudoId::kPseudoIdViewTransitionNew
        )
    }
}

/// Settings read by Style. The document owns the only live copy.
pub struct StyleSettings {
    pub select_source_features: DOMSelectSourceFeatures,
    pub default_font_size: f32,
    pub default_fixed_font_size: f32,
    pub text_areas_are_resizable: bool,
    pub scripting_enabled: bool,
    pub minimum_logical_font_size: i32,
    pub accessibility_scale_factor: f64,
    pub text_scale_meta_present: bool,
}
impl Default for StyleSettings {
    fn default() -> Self {
        Self {
            select_source_features: Default::default(),
            default_font_size: 16.,
            default_fixed_font_size: 13.,
            text_areas_are_resizable: true,
            scripting_enabled: false,
            minimum_logical_font_size: 0,
            accessibility_scale_factor: 1.0,
            text_scale_meta_present: false,
        }
    }
}
impl StyleSettings {
    pub fn TextScaleMetaTagPresent(&self) -> bool {
        foundation::RuntimeEnabledFeatures::TextScaleMetaTagEnabled()
            && self.text_scale_meta_present
    }
}

#[derive(Clone, Copy, Debug)]
pub enum DateTimeCustomStyleError {
    FontPending,
    FontUnavailable,
    OwnerRetired,
    InvalidNativeTree,
}
pub trait DateTimeCustomStyleTextMetrics {
    fn TextWidth(
        &self,
        text: &[u16],
        original: &ComputedStyle,
    ) -> Result<f32, DateTimeCustomStyleError>;
}
/// Text candidates keyed by stable field identity. Literal children have
/// no entry. Style reads their current text only when measuring the field.
pub struct DateTimeStyleData {
    pub wrapper_node: u64,
    pub candidates: HashMap<u64, Vec<Vec<u16>>>,
}

/// HTMLFontElement::ParseFontSize and CssValueFromFontSizeNumber
/// (core/html/html_font_element.cc:44-114,131-157 at 6c1d401f).
/// Only the ASCII prefix matters for both UTF-8 and WTF-16 attributes.
pub fn CssValueFromFontSizeNumber<T: Copy + Into<u16>>(units: &[T]) -> Option<CSSValueID> {
    let mut chars = units.iter().copied().map(Into::into).peekable();
    while chars
        .next_if(|c| matches!(*c, 9 | 10 | 12 | 13 | 32))
        .is_some()
    {}
    let mode = match chars.next_if(|c| matches!(*c, 43 | 45)) {
        Some(43) => 1,
        Some(45) => -1,
        _ => 0,
    };
    let mut digits = chars.take_while(|c| (48..=57).contains(c));
    let first = i32::from(digits.next()? - 48);
    let mut value = digits
        .try_fold(first, |n, c| {
            n.checked_mul(10)?.checked_add(i32::from(c - 48))
        })
        .unwrap_or(0);
    value = match mode {
        1 => value.checked_add(3).unwrap_or(value),
        -1 => 3i32.checked_sub(value).unwrap_or(value),
        _ => value,
    };
    Some(match value.clamp(1, 7) {
        1 => CSSValueID::kXSmall,
        2 => CSSValueID::kSmall,
        3 => CSSValueID::kMedium,
        4 => CSSValueID::kLarge,
        5 => CSSValueID::kXLarge,
        6 => CSSValueID::kXxLarge,
        _ => CSSValueID::kXxxLarge,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CustomElementState {
    Uncustomized,
    Undefined,
    Precustomized,
    Custom,
    Failed,
}

// cpp: dom/user_interaction_state.h:13-22
// Each slot names the live Element, as Blink's Document holds
// `Member<Element>` (document.h focused_element_, hover_element_,
// active_element_).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserInteractionState {
    /// Document::focused_element_.
    pub focused_element: Option<Element>,
    /// The focused element while it matches `:focus-visible`.
    pub focus_visible_element: Option<Element>,
    /// Document::hover_element_.
    pub hover_element: Option<Element>,
    /// Document::active_element_.
    pub active_element: Option<Element>,
    /// cpp: ListBoxSelectType::active_selection_end_ together with
    /// is_in_non_contiguous_selection_. This is present only while a multiple
    /// listbox is moving its active end without changing selectedness.
    pub multi_select_focused_option: Option<Element>,
}

impl UserInteractionState {
    pub fn Elements(self) -> [Option<Element>; 5] {
        [
            self.focused_element,
            self.focus_visible_element,
            self.hover_element,
            self.active_element,
            self.multi_select_focused_option,
        ]
    }
}
