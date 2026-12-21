//! Blink core/url_pattern/url_pattern_component.h and .cc at 6c1d401f: one
//! compiled URL component pattern (url_pattern::Component).

use std::cell::Cell;
use std::cmp::Ordering;
use std::collections::HashMap;

use liburlpattern::{Modifier, Options, Part, PartType, Pattern};

use super::canon;
use super::script_regexp::ScriptRegexpRunner;

/// url_pattern_component.h:37-46 Component::Type.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ComponentType {
    kProtocol,
    kUsername,
    kPassword,
    kHostname,
    kPort,
    kPathname,
    kSearch,
    kHash,
}

// url_pattern_component.cc:40-60 TypeToString.
fn TypeToString(type_: ComponentType) -> &'static str {
    match type_ {
        ComponentType::kProtocol => "protocol",
        ComponentType::kUsername => "username",
        ComponentType::kPassword => "password",
        ComponentType::kHostname => "hostname",
        ComponentType::kPort => "port",
        ComponentType::kPathname => "pathname",
        ComponentType::kSearch => "search",
        ComponentType::kHash => "hash",
    }
}

/// url_pattern_options.h: the URLPatternOptions the components read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct URLPatternOptions {
    pub ignore_case: bool,
}

type EncodeCallbackFn = fn(&str) -> Result<String, String>;

// url_pattern_component.cc:65-153 GetEncodeCallback (the
// kURLPatternDummyURLCanonicalization branch, enabled by default).
// `should_treat_as_standard_url` is used if and only if `type_` is
// kPathname.
fn GetEncodeCallback(
    pattern_utf8: &str,
    type_: ComponentType,
    should_treat_as_standard_url: Option<bool>,
) -> EncodeCallbackFn {
    match type_ {
        ComponentType::kProtocol => canon::ProtocolEncodeCallback,
        ComponentType::kUsername => canon::UsernameEncodeCallback,
        ComponentType::kPassword => canon::PasswordEncodeCallback,
        ComponentType::kHostname => {
            if canon::TreatAsIPv6Hostname(pattern_utf8) {
                canon::IPv6HostnameEncodeCallback
            } else {
                canon::HostnameEncodeCallback
            }
        }
        ComponentType::kPort => canon::PortEncodeCallback,
        // A "standard" URL flattens `.` / `..` and fully percent-encodes; a
        // "path" (cannot-be-a-base) URL uses the opaque pathname behavior.
        ComponentType::kPathname => {
            if should_treat_as_standard_url.expect("a pathname component has a protocol") {
                canon::StandardPathnameEncodeCallback
            } else {
                canon::OpaquePathnameEncodeCallback
            }
        }
        ComponentType::kSearch => canon::SearchEncodeCallback,
        ComponentType::kHash => canon::HashEncodeCallback,
    }
}

// url_pattern_component.cc:158-194 GetOptions: strict, no delimiter or
// prefix, case sensitivity from the external options; hostnames delimit
// at `.`, standard pathnames at `/` (also their automatic prefix).
fn GetOptions(
    type_: ComponentType,
    should_treat_as_standard_url: Option<bool>,
    external_options: &URLPatternOptions,
) -> Options {
    let mut value = Options {
        delimiter_list: String::new(),
        prefix_list: String::new(),
        sensitive: !external_options.ignore_case,
        strict: true,
        ..Options::default()
    };

    if type_ == ComponentType::kHostname {
        value.delimiter_list = ".".into();
    } else if type_ == ComponentType::kPathname
        && should_treat_as_standard_url.expect("a pathname component has a protocol")
    {
        value.delimiter_list = "/".into();
        value.prefix_list = "/".into();
    }

    value
}

// url_pattern_component.cc:196-232 ComparePart: type (kFixed > kRegex >
// kSegmentWildcard > kFullWildcard), then modifier (kNone > kOneOrMore >
// kOptional > kZeroOrMore), then prefix, value and suffix bytewise (all
// URL-encoded ASCII).
fn ComparePart(lh: &Part, rh: &Part) -> i32 {
    let left = (lh.type_, lh.modifier, &lh.prefix, &lh.value, &lh.suffix);
    let right = (rh.type_, rh.modifier, &rh.prefix, &rh.value, &rh.suffix);
    match left.cmp(&right) {
        Ordering::Less => -1,
        Ordering::Equal => 0,
        Ordering::Greater => 1,
    }
}

/// url_pattern_component.h:32-138 Component.
#[derive(Debug)]
pub struct Component {
    type_: ComponentType,
    /// The parsed pattern.
    pattern_: Pattern,
    /// The pattern's regular expression, compiled to check its validity;
    /// only when the pattern cannot be matched directly
    /// (`pattern_.CanDirectMatch()` false).
    regexp_: Option<String>,
    /// Whether the regular expression ignores case ('i').
    ignore_case_: bool,
    /// The names of the regular expression's capture groups, in order.
    name_list_: Vec<String>,
    /// The cached ShouldTreatAsStandardURL of a protocol component.
    should_treat_as_standard_url_: Cell<Option<bool>>,
}

impl Component {
    /// url_pattern_component.cc:237-324 Compile: `pattern` (null defaults
    /// to `*`) for component `type_`, or the TypeError message.
    pub fn Compile(
        pattern: Option<&str>,
        type_: ComponentType,
        protocol_component: Option<&Component>,
        external_options: &URLPatternOptions,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> Result<Component, String> {
        let should_treat_as_standard_url =
            protocol_component.map(|protocol| protocol.ShouldTreatAsStandardURL(regexp));
        let options = GetOptions(type_, should_treat_as_standard_url, external_options);

        let final_pattern = pattern.unwrap_or("*");
        let encode = GetEncodeCallback(final_pattern, type_, should_treat_as_standard_url);
        let encode_callback = |input: &str| encode(input);

        let pattern = liburlpattern::Parse(final_pattern, &encode_callback, &options).map_err(|message| {
            format!("Invalid {} pattern '{final_pattern}'. {message}", TypeToString(type_))
        })?;

        let mut name_list = Vec::new();
        let mut regexp_string = None;

        if !pattern.CanDirectMatch() {
            // The regular expression and its group names.
            let source = pattern.GenerateRegexString(Some(&mut name_list));

            // Compile it to verify it is valid.
            debug_assert!(source.is_ascii());
            let ignore_case = !options.sensitive;
            if !regexp.IsValid(&source, ignore_case) {
                // A custom regexp group is illegal: compile each one alone to
                // identify the culprit.
                for part in pattern.PartList() {
                    if part.type_ != PartType::kRegex {
                        continue;
                    }
                    debug_assert!(part.value.is_ascii());
                    if regexp.IsValid(&part.value, ignore_case) {
                        continue;
                    }
                    return Err(format!(
                        "Invalid {} pattern '{final_pattern}'. Custom regular expression group '{}' is invalid.",
                        TypeToString(type_),
                        part.value
                    ));
                }
                // No bad group found, but the whole expression is invalid.
                return Err(format!(
                    "Invalid {} pattern '{final_pattern}'. An unexpected error has occurred.",
                    TypeToString(type_)
                ));
            }
            regexp_string = Some(source);
        }

        Ok(Component {
            type_,
            pattern_: pattern,
            regexp_: regexp_string,
            ignore_case_: !options.sensitive,
            name_list_: name_list,
            should_treat_as_standard_url_: Cell::new(None),
        })
    }

    /// url_pattern_component.cc:326-357 Compare: a mostly lexicographical
    /// ordering of the part lists; more restrictive patterns are greater.
    pub fn Compare(lh: &Component, rh: &Component) -> i32 {
        let left = lh.pattern_.PartList();
        let right = rh.pattern_.PartList();

        let mut i = 0;
        while i < left.len() && i < right.len() {
            let r = ComparePart(&left[i], &right[i]);
            if r != 0 {
                return r;
            }
            i += 1;
        }

        // The longer list's next part compares to an empty kFixed part, so
        // "/foo/" is greater than "/foo/*".
        let empty = Part::NewFixed(PartType::kFixed, String::new(), Modifier::kNone);
        if i == left.len() && i != right.len() {
            return ComparePart(&empty, &right[i]);
        } else if i != left.len() && i == right.len() {
            return ComparePart(&left[i], &empty);
        }

        0
    }

    pub fn type_(&self) -> ComponentType {
        self.type_
    }

    /// url_pattern_component.cc:369-425 Match: whether `input` matches;
    /// the (name, value) group pairs are appended to `group_list` (a group
    /// that matched nothing optional is `None`).
    pub fn Match(
        &self,
        input: &str,
        group_list: Option<&mut Vec<(String, Option<String>)>>,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> bool {
        if let Some(source) = &self.regexp_ {
            let Some(value_list) = regexp.Match(source, self.ignore_case_, input) else {
                return false;
            };
            if let Some(group_list) = group_list {
                // Named capture groups inside custom regexps add values
                // beyond the name list (crbug.com/494341467); the first
                // values belong to the names.
                group_list.reserve(self.name_list_.len());
                for (i, name) in self.name_list_.iter().enumerate() {
                    group_list.push((name.clone(), value_list.get(i).cloned().flatten()));
                }
            }
            return true;
        }

        // No regexp: match against the pattern directly.
        self.pattern_.DirectMatch(input, group_list)
    }

    /// url_pattern_component.cc:427-429 GeneratePatternString.
    pub fn GeneratePatternString(&self) -> String {
        self.pattern_.GeneratePatternString()
    }

    /// url_pattern_component.cc:431-445 ShouldTreatAsStandardURL: whether a
    /// protocol pattern matches any standard scheme (`http`, `http{s}?`,
    /// `*`, ...); cached once computed.
    pub fn ShouldTreatAsStandardURL(&self, regexp: &mut ScriptRegexpRunner<'_, '_>) -> bool {
        debug_assert_eq!(self.type_, ComponentType::kProtocol);
        if let Some(value) = self.should_treat_as_standard_url_.get() {
            return value;
        }
        let value = canon::STANDARD_SCHEMES
            .iter()
            .any(|scheme| self.Match(scheme, None, regexp));
        self.should_treat_as_standard_url_.set(Some(value));
        value
    }

    /// url_pattern_component.h:102 HasRegExpGroups.
    pub fn HasRegExpGroups(&self) -> bool {
        self.pattern_.HasRegexGroups()
    }

    /// url_pattern_component.cc:447-473 Generate: the component string with
    /// `groups` substituted (URLPattern.generate, RuntimeEnabled
    /// URLPatternGenerate, experimental: not bound).
    pub fn Generate(&self, groups: &[(String, String)], should_treat_as_standard_url: bool) -> Result<String, String> {
        let pattern_string = self.pattern_.GeneratePatternString();
        let encode = GetEncodeCallback(&pattern_string, self.type_, Some(should_treat_as_standard_url));
        let callback = |input: &str| encode(input);
        let mut groups_map = HashMap::new();
        for (key, value) in groups {
            let inserted = groups_map.insert(key.clone(), value.clone()).is_none();
            // Duplicated key names should not happen.
            assert!(inserted);
        }
        self.pattern_.Generate(&groups_map, &callback)
    }

    /// url_pattern_component.cc:475-477 PartList.
    pub fn PartList(&self) -> &[Part] {
        self.pattern_.PartList()
    }
}
