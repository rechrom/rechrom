//! third_party/liburlpattern/options.h:23-57.

/// A structure that may be provided to [`crate::Parse`] to control matching
/// behavior: the union of path-to-regexp's ParseOptions and
/// TokensToRegexpOptions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    /// The characters that are segment separators for a kSegmentWildcard
    /// (`:foo` without a custom regular expression); also optionally
    /// permitted at the end of an input string when `strict` is false.
    pub delimiter_list: String,
    /// The characters automatically treated as a prefix when they appear
    /// before a kName or kRegex token.
    pub prefix_list: String,
    /// True if matching should be case sensitive.
    pub sensitive: bool,
    /// When true matching does not permit an optional trailing delimiter.
    pub strict: bool,
    /// When true requires matching to the end of the input string.
    pub end: bool,
    /// When true requires matching to begin at the start of the input.
    pub start: bool,
    /// Characters that can also signal the "end" of an input string.
    pub ends_with: String,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            delimiter_list: "/#?".into(),
            prefix_list: "./".into(),
            sensitive: false,
            strict: false,
            end: true,
            start: true,
            ends_with: String::new(),
        }
    }
}
