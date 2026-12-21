//! third_party/liburlpattern/pattern.h and pattern.cc.

use std::collections::HashMap;

use crate::options::Options;
use crate::part::{Modifier, Part, PartType};
use crate::utils::{
    kFullWildcardRegex, EncodeCallback, EscapePatternStringAndAppend, EscapeRegexpStringAndAppend,
    IsNameCodepoint,
};

// pattern.cc:30-44.
fn AppendModifier(modifier: Modifier, append_target: &mut String) {
    match modifier {
        Modifier::kZeroOrMore => append_target.push('*'),
        Modifier::kOptional => append_target.push('?'),
        Modifier::kOneOrMore => append_target.push('+'),
        Modifier::kNone => {}
    }
}

/// pattern.h:29-111: a successfully parsed pattern string, whose part list
/// generates a regular expression string or matches input directly.
#[derive(Clone, Debug)]
pub struct Pattern {
    part_list_: Vec<Part>,
    options_: Options,
    segment_wildcard_regex_: String,
}

impl Pattern {
    /// pattern.cc:59-64.
    pub fn new(part_list: Vec<Part>, options: Options, segment_wildcard_regex: String) -> Self {
        Self {
            part_list_: part_list,
            options_: options,
            segment_wildcard_regex_: segment_wildcard_regex,
        }
    }

    pub fn PartList(&self) -> &[Part] {
        &self.part_list_
    }

    /// pattern.cc:66-227 GeneratePatternString: a canonical pattern string
    /// for the parsed pattern (no-op syntax removed, encoding applied,
    /// default regular expressions simplified).
    pub fn GeneratePatternString(&self) -> String {
        let estimated_length: usize = self
            .part_list_
            .iter()
            .map(|part| part.prefix.len() + part.value.len() + part.suffix.len() + 3)
            .sum();
        let mut result = String::with_capacity(estimated_length);

        for (i, part) in self.part_list_.iter().enumerate() {
            if part.type_ == PartType::kFixed {
                // A simple fixed string part.
                if part.modifier == Modifier::kNone {
                    EscapePatternStringAndAppend(&part.value, &mut result);
                    continue;
                }
                // A fixed string with a modifier needs a grouping; e.g.
                // `{foo}?`.
                result.push('{');
                EscapePatternStringAndAppend(&part.value, &mut result);
                result.push('}');
                AppendModifier(part.modifier, &mut result);
                continue;
            }

            let custom_name = part.HasCustomName();

            // 1. A grouping is needed for a non-automatic prefix or any
            //    suffix.
            let mut needs_grouping = !part.suffix.is_empty()
                || (!part.prefix.is_empty()
                    && (part.prefix.len() != 1
                        || !self.options_.prefix_list.contains(part.prefix.chars().next().unwrap())));

            // 2. ... or when followed by a matching group that could be read
            //    as part of this one: `{:foo}(...)`, `{:foo}bar`.
            let next_part = self.part_list_.get(i + 1);
            if !needs_grouping
                && custom_name
                && part.type_ == PartType::kSegmentWildcard
                && part.modifier == Modifier::kNone
            {
                if let Some(next_part) = next_part {
                    if next_part.prefix.is_empty() && next_part.suffix.is_empty() {
                        if next_part.type_ == PartType::kFixed {
                            needs_grouping = next_part
                                .value
                                .chars()
                                .next()
                                .is_some_and(|codepoint| IsNameCodepoint(codepoint, false));
                        } else {
                            needs_grouping = !next_part.HasCustomName();
                        }
                    }
                }
            }

            // 3. ... or when preceded by a fixed text part ending with an
            //    implicit prefix character (`\\/*` or `/{*}`).
            let last_part = if i > 0 { self.part_list_.get(i - 1) } else { None };
            if !needs_grouping && part.prefix.is_empty() {
                if let Some(last_part) = last_part {
                    if last_part.type_ == PartType::kFixed {
                        debug_assert!(!last_part.value.is_empty());
                        needs_grouping = last_part
                            .value
                            .chars()
                            .last()
                            .is_some_and(|c| self.options_.prefix_list.contains(c));
                    }
                }
            }

            // { <prefix> <value> <suffix> } <modifier>
            if needs_grouping {
                result.push('{');
            }

            EscapePatternStringAndAppend(&part.prefix, &mut result);

            if custom_name {
                result.push(':');
                result.push_str(&part.name);
            }

            match part.type_ {
                PartType::kRegex => {
                    result.push('(');
                    result.push_str(&part.value);
                    result.push(')');
                }
                PartType::kSegmentWildcard => {
                    // A custom name like `:foo` gets the segment wildcard
                    // automatically.
                    if !custom_name {
                        result.push('(');
                        result.push_str(&self.segment_wildcard_regex_);
                        result.push(')');
                    }
                }
                PartType::kFullWildcard => {
                    // The `*` shorthand only when it cannot be mistaken for
                    // a modifier of the preceding group and the group has no
                    // custom name, grouping or prefix.
                    let shorthand = !custom_name
                        && (last_part.is_none_or(|last_part| {
                            last_part.type_ == PartType::kFixed || last_part.modifier != Modifier::kNone
                        }) || needs_grouping
                            || !part.prefix.is_empty());
                    if shorthand {
                        result.push('*');
                    } else {
                        result.push('(');
                        result.push_str(kFullWildcardRegex);
                        result.push(')');
                    }
                }
                PartType::kFixed => unreachable!(),
            }

            // A `:foo` segment wildcard followed by a suffix that could be
            // read as part of the name escapes the suffix's start
            // (`:foo\\bar`).
            if part.type_ == PartType::kSegmentWildcard
                && custom_name
                && part
                    .suffix
                    .chars()
                    .next()
                    .is_some_and(|codepoint| IsNameCodepoint(codepoint, false))
            {
                result.push('\\');
            }

            EscapePatternStringAndAppend(&part.suffix, &mut result);

            if needs_grouping {
                result.push('}');
            }

            if part.modifier != Modifier::kNone {
                AppendModifier(part.modifier, &mut result);
            }
        }

        result
    }

    /// pattern.cc:232-428 GenerateRegexString: an ECMA-262 regular
    /// expression equivalent to this pattern; the group names, in capture
    /// order, are appended to `name_list_out`. (RegexStringLength, which
    /// only pre-sizes the result, is not translated.)
    pub fn GenerateRegexString(&self, mut name_list_out: Option<&mut Vec<String>>) -> String {
        let mut result = String::new();

        // Anchor to the start of the string if configured to.
        if self.options_.start {
            result.push('^');
        }

        for part in &self.part_list_ {
            // <escaped-fixed-value> or (?:<escaped-fixed-value>)<modifier>
            if part.type_ == PartType::kFixed {
                if part.modifier == Modifier::kNone {
                    EscapeRegexpStringAndAppend(&part.value, &mut result);
                } else {
                    result.push_str("(?:");
                    EscapeRegexpStringAndAppend(&part.value, &mut result);
                    result.push(')');
                    AppendModifier(part.modifier, &mut result);
                }
                continue;
            }

            // Every remaining part has a name.
            debug_assert!(!part.name.is_empty());
            if let Some(name_list) = name_list_out.as_deref_mut() {
                name_list.push(part.name.clone());
            }

            let regex_value: &str = match part.type_ {
                PartType::kSegmentWildcard => &self.segment_wildcard_regex_,
                PartType::kFullWildcard => kFullWildcardRegex,
                _ => &part.value,
            };

            // No prefix or suffix:
            //
            //  (<regex-value>)<modifier>       (no or optional modifier)
            //  ((?:<regex-value>)<modifier>)   (repeating modifier)
            if part.prefix.is_empty() && part.suffix.is_empty() {
                if part.modifier == Modifier::kNone || part.modifier == Modifier::kOptional {
                    result.push('(');
                    result.push_str(regex_value);
                    result.push(')');
                    AppendModifier(part.modifier, &mut result);
                } else {
                    result.push_str("((?:");
                    result.push_str(regex_value);
                    result.push(')');
                    AppendModifier(part.modifier, &mut result);
                    result.push(')');
                }
                continue;
            }

            // Non-repeating parts with a prefix and / or suffix:
            //
            //  (?:<prefix>(<regex-value>)<suffix>)<modifier>
            if part.modifier == Modifier::kNone || part.modifier == Modifier::kOptional {
                result.push_str("(?:");
                EscapeRegexpStringAndAppend(&part.prefix, &mut result);
                result.push('(');
                result.push_str(regex_value);
                result.push(')');
                EscapeRegexpStringAndAppend(&part.suffix, &mut result);
                result.push(')');
                AppendModifier(part.modifier, &mut result);
                continue;
            }

            // Repeating parts exclude the initial prefix and the final
            // suffix but include them between repeated elements:
            //
            //  (?:<prefix>((?:<regex-value>)(?:<suffix><prefix>(?:<regex-value>))*)<suffix>)?
            result.push_str("(?:");
            EscapeRegexpStringAndAppend(&part.prefix, &mut result);
            result.push_str("((?:");
            result.push_str(regex_value);
            result.push_str(")(?:");
            EscapeRegexpStringAndAppend(&part.suffix, &mut result);
            EscapeRegexpStringAndAppend(&part.prefix, &mut result);
            result.push_str("(?:");
            result.push_str(regex_value);
            result.push_str("))*)");
            EscapeRegexpStringAndAppend(&part.suffix, &mut result);
            result.push(')');
            if part.modifier == Modifier::kZeroOrMore {
                result.push('?');
            }
        }

        // Anchored to the end of the input string.
        if self.options_.end {
            // In non-strict mode an optional trailing delimiter is permitted:
            //  [<delimiter chars>]?
            if !self.options_.strict {
                self.AppendDelimiterList(&mut result);
                result.push('?');
            }

            if self.options_.ends_with.is_empty() {
                result.push('$');
            } else {
                //  (?=[<ends_with chars>]|$)
                result.push_str("(?=");
                self.AppendEndsWith(&mut result);
                result.push(')');
            }

            return result;
        }

        // Not anchored to the end of the input string:
        //
        //  (?:[<delimiter chars>](?=[<ends_with chars>]|$))?
        if !self.options_.strict {
            result.push_str("(?:");
            self.AppendDelimiterList(&mut result);
            result.push_str("(?=");
            self.AppendEndsWith(&mut result);
            result.push_str("))?");
        }

        // A pattern not ending in a delimiter also anchors to a delimiter:
        //
        //  (?=[<delimiter chars>]|[<ends_with chars>]|$)
        let mut end_delimited = false;
        if let Some(last_part) = self.part_list_.last() {
            if last_part.type_ == PartType::kFixed && last_part.modifier == Modifier::kNone {
                debug_assert!(!last_part.value.is_empty());
                end_delimited = last_part
                    .value
                    .chars()
                    .last()
                    .is_some_and(|c| self.options_.delimiter_list.contains(c));
            }
        }
        if !end_delimited {
            result.push_str("(?=");
            self.AppendDelimiterList(&mut result);
            result.push('|');
            self.AppendEndsWith(&mut result);
            result.push(')');
        }

        result
    }

    /// pattern.cc:430-437 HasRegexGroups: whether any part is kRegex.
    pub fn HasRegexGroups(&self) -> bool {
        self.part_list_.iter().any(|part| part.type_ == PartType::kRegex)
    }

    /// pattern.cc:439-448 CanDirectMatch: only with URLPattern's options,
    /// for an empty pattern, a lone full wildcard or lone fixed text.
    pub fn CanDirectMatch(&self) -> bool {
        if !self.options_.start || !self.options_.end || !self.options_.strict || !self.options_.sensitive {
            return false;
        }
        self.part_list_.is_empty() || self.IsOnlyFullWildcard() || self.IsOnlyFixedText()
    }

    /// pattern.cc:450-471 DirectMatch: whether `input` matches without a
    /// regular expression; the matched groups (name, value) are appended to
    /// `group_list_out`. Only valid when [`Self::CanDirectMatch`].
    pub fn DirectMatch(&self, input: &str, group_list_out: Option<&mut Vec<(String, Option<String>)>>) -> bool {
        debug_assert!(self.CanDirectMatch());

        if self.part_list_.is_empty() {
            return input.is_empty();
        }

        if self.IsOnlyFullWildcard() {
            if let Some(group_list) = group_list_out {
                group_list.push((self.part_list_[0].name.clone(), Some(input.to_owned())));
            }
            return true;
        }

        if self.IsOnlyFixedText() {
            return self.part_list_[0].value == input;
        }

        false
    }

    /// pattern.cc:473-534 Generate: a component string with the named
    /// segment wildcards filled from `groups`, each value encoded by
    /// `callback`. Only patterns of fixed text and custom-named segment
    /// wildcards without modifiers are supported.
    pub fn Generate(&self, groups: &HashMap<String, String>, callback: EncodeCallback<'_>) -> Result<String, String> {
        let mut result = String::new();
        for p in &self.part_list_ {
            if p.modifier != Modifier::kNone {
                return Err("Patterns with modifiers are not supported.".into());
            }
            match p.type_ {
                PartType::kFixed => {
                    debug_assert!(p.prefix.is_empty() && p.suffix.is_empty());
                    result.push_str(&p.value);
                }
                PartType::kSegmentWildcard => {
                    if !p.HasCustomName() {
                        // An input RegExp identical to the segment wildcard
                        // regex string; e.g. { pathname: "/([^\\/]+?)" }.
                        return Err("Segment-Wildcards with numeric names are not supported.".into());
                    }
                    // Names are not encoded; values are.
                    let Some(value) = groups.get(&p.name) else {
                        return Err(format!("No input found for `{}`", p.name));
                    };
                    let value = callback(value)?;
                    for delimiter in self.options_.delimiter_list.chars() {
                        if value.contains(delimiter) {
                            return Err(format!(
                                "Unsupported input: `{value}` contains delimiter char `{delimiter}`."
                            ));
                        }
                    }
                    result.push_str(&p.prefix);
                    result.push_str(&value);
                    result.push_str(&p.suffix);
                }
                PartType::kFullWildcard | PartType::kRegex => {
                    return Err("Patterns with Full-Wildcards or RegExp are not supported.".into());
                }
            }
        }
        Ok(result)
    }

    // pattern.cc:630-634.
    fn AppendDelimiterList(&self, append_target: &mut String) {
        append_target.push('[');
        EscapeRegexpStringAndAppend(&self.options_.delimiter_list, append_target);
        append_target.push(']');
    }

    // pattern.cc:640-644.
    fn AppendEndsWith(&self, append_target: &mut String) {
        append_target.push('[');
        EscapeRegexpStringAndAppend(&self.options_.ends_with, append_target);
        append_target.push_str("]|$");
    }

    // pattern.cc:650-658: the modifier does not matter, an optional or
    // repeated full wildcard is functionally equivalent.
    fn IsOnlyFullWildcard(&self) -> bool {
        if self.part_list_.len() != 1 {
            return false;
        }
        let part = &self.part_list_[0];
        part.type_ == PartType::kFullWildcard && part.prefix.is_empty() && part.suffix.is_empty()
    }

    // pattern.cc:660-671.
    fn IsOnlyFixedText(&self) -> bool {
        if self.part_list_.len() != 1 {
            return false;
        }
        let part = &self.part_list_[0];
        let result = part.type_ == PartType::kFixed && part.modifier == Modifier::kNone;
        if result {
            debug_assert!(part.prefix.is_empty());
            debug_assert!(part.suffix.is_empty());
        }
        result
    }
}
