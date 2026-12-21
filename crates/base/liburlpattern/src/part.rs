//! third_party/liburlpattern/part.h and part.cc.

/// part.h:17-30. Numeric values are set such that more restrictive values
/// come last; URLPattern's component comparison depends on that order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PartType {
    /// A part that matches any character to the end of the input string.
    kFullWildcard = 0,
    /// A part that matches any character to the next segment separator.
    kSegmentWildcard = 1,
    /// A part with a custom regular expression.
    kRegex = 2,
    /// A fixed, non-variable part of the pattern (kChar and kEscapedChar
    /// tokens).
    kFixed = 3,
}

/// part.h:34-46. Numeric values are set such that more restrictive values
/// come last.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Modifier {
    /// The `*` modifier.
    kZeroOrMore = 0,
    /// The `?` modifier.
    kOptional = 1,
    /// The `+` modifier.
    kOneOrMore = 2,
    /// No modifier.
    kNone = 3,
}

/// part.h:50-89: one part of a parsed Pattern.
#[derive(Clone, Debug)]
pub struct Part {
    pub type_: PartType,
    /// Only kRegex, kSegmentWildcard and kFullWildcard parts have a name.
    pub name: String,
    /// A fixed prefix expected before any regex or wildcard match (empty for
    /// kFixed parts).
    pub prefix: String,
    /// The fixed string of a kFixed part, the regular expression of a
    /// kRegex part, empty for the wildcards.
    pub value: String,
    /// A fixed suffix expected after any regex or wildcard match (empty for
    /// kFixed parts).
    pub suffix: String,
    pub modifier: Modifier,
}

impl PartialEq for Part {
    /// part.h:92-95 operator==: the type is not compared.
    fn eq(&self, rh: &Self) -> bool {
        self.name == rh.name
            && self.prefix == rh.prefix
            && self.value == rh.value
            && self.suffix == rh.suffix
            && self.modifier == rh.modifier
    }
}

impl Part {
    /// part.cc:49-52: a kFixed part.
    pub fn NewFixed(type_: PartType, value: String, modifier: Modifier) -> Self {
        debug_assert_eq!(type_, PartType::kFixed);
        Self {
            type_,
            name: String::new(),
            prefix: String::new(),
            value,
            suffix: String::new(),
            modifier,
        }
    }

    /// part.cc:54-71: a matching-group part.
    pub fn New(
        type_: PartType,
        name: String,
        prefix: String,
        value: String,
        suffix: String,
        modifier: Modifier,
    ) -> Self {
        debug_assert_ne!(type_, PartType::kFixed);
        debug_assert!(!name.is_empty());
        if type_ == PartType::kFullWildcard || type_ == PartType::kSegmentWildcard {
            debug_assert!(value.is_empty());
        }
        Self {
            type_,
            name,
            prefix,
            value,
            suffix,
            modifier,
        }
    }

    /// part.cc:73-79 HasCustomName: a `:foo` name, not an automatically
    /// assigned number (custom names follow identifier rules, so the first
    /// character is never a digit).
    pub fn HasCustomName(&self) -> bool {
        self.name.as_bytes().first().is_some_and(|c| !c.is_ascii_digit())
    }
}
