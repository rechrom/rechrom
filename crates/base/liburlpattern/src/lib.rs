//! Chromium third_party/liburlpattern at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15: the translation of
//! path-to-regexp that URLPattern (Blink core/url_pattern) compiles each
//! component pattern with.
//!
//! - [`tokenize`] (tokenize.cc): the pattern string to lexical tokens, in
//!   the strict or lenient policy.
//! - [`parse`] (parse.cc): the tokens to a [`Pattern`]'s part list, with
//!   the caller's encoding callback canonicalizing fixed text.
//! - [`pattern`] (pattern.cc): the canonical pattern string, the ECMAScript
//!   regular expression and its group names, direct matching, generation.
//! - [`constructor_string_parser`] (constructor_string_parser.cc): a whole
//!   URL pattern string split into its component pattern strings.
//! - [`part`], [`options`], [`utils`]: the part values, parse options and
//!   escaping helpers.
//!
//! Strings are UTF-8 and indices are byte offsets, as in the C++ library
//! (which reads `std::string_view` with U8_NEXT); a Rust `&str` is always
//! valid UTF-8, so the "Invalid UTF-8 codepoint" errors cannot occur.
//! Errors are absl::Status messages (`String`).

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case, non_camel_case_types, non_upper_case_globals)]

pub mod constructor_string_parser;
pub mod options;
pub mod parse;
pub mod part;
pub mod pattern;
pub mod tokenize;
pub mod utils;

pub use constructor_string_parser::{ConstructorStringParser, ConstructorStringParserResult};
pub use options::Options;
pub use parse::Parse;
pub use part::{Modifier, Part, PartType};
pub use pattern::Pattern;
pub use tokenize::{Token, TokenType, TokenizePolicy, Tokenize};
pub use utils::{EncodeCallback, EscapePatternStringAndAppend, EscapeRegexpString, kFullWildcardRegex};
