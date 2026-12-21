//! third_party/liburlpattern/parse.h and parse.cc: a translation of
//! path-to-regexp's parser
//! (https://github.com/pillarjs/path-to-regexp/blob/125c43e6481f68cc771a5af22b914acdb8c5ba1f/src/index.ts#L126-L232).

use std::collections::HashSet;

use crate::options::Options;
use crate::part::{Modifier, Part, PartType};
use crate::pattern::Pattern;
use crate::tokenize::{Token, TokenType, TokenTypeToString, Tokenize, TokenizePolicy};
use crate::utils::{kFullWildcardRegex, EncodeCallback, EscapeRegexpString};

// parse.cc:27-279: the parser state.
struct State<'a, 'c> {
    token_list_: Vec<Token<'a>>,
    encode_callback_: EncodeCallback<'c>,
    options_: Options,
    // The regex value given to a lone kName token; depends on the
    // delimiter list.
    segment_wildcard_regex_: String,
    part_list_: Vec<Part>,
    name_set_: HashSet<String>,
    // kChar and kEscapedChar values pending a kFixed part.
    pending_fixed_value_: String,
    index_: usize,
    next_key_: u32,
}

impl<'a, 'c> State<'a, 'c> {
    fn new(token_list: Vec<Token<'a>>, encode_callback: EncodeCallback<'c>, options: Options) -> Self {
        let segment_wildcard_regex_ = format!("[^{}]+?", EscapeRegexpString(&options.delimiter_list));
        Self {
            token_list_: token_list,
            encode_callback_: encode_callback,
            options_: options,
            segment_wildcard_regex_,
            part_list_: Vec::new(),
            name_set_: HashSet::new(),
            pending_fixed_value_: String::new(),
            index_: 0,
            next_key_: 0,
        }
    }

    // parse.cc:40.
    fn HasMoreTokens(&self) -> bool {
        self.index_ < self.token_list_.len()
    }

    // parse.cc:44-55 TryConsume.
    fn TryConsume(&mut self, type_: TokenType) -> Option<Token<'a>> {
        debug_assert!(self.index_ < self.token_list_.len());
        let next = self.token_list_[self.index_];
        if next.type_ != type_ {
            return None;
        }
        // The last token should always be kEnd.
        if self.index_ + 1 == self.token_list_.len() {
            debug_assert_eq!(next.type_, TokenType::kEnd);
        }
        self.index_ += 1;
        Some(next)
    }

    // parse.cc:59-67 MustConsume.
    fn MustConsume(&mut self, type_: TokenType) -> Result<Token<'a>, String> {
        debug_assert!(self.index_ < self.token_list_.len());
        if let Some(token) = self.TryConsume(type_) {
            return Ok(token);
        }
        let current = self.token_list_[self.index_];
        Err(format!(
            "Unexpected {} '{}' at index {}, expected {}.",
            TokenTypeToString(current.type_),
            current.value,
            current.index,
            TokenTypeToString(type_)
        ))
    }

    // parse.cc:69-74.
    fn TryConsumeModifier(&mut self) -> Option<Token<'a>> {
        self.TryConsume(TokenType::kOtherModifier)
            .or_else(|| self.TryConsume(TokenType::kAsterisk))
    }

    // parse.cc:78-92 ConsumeText: sequential kChar and kEscapedChar values.
    fn ConsumeText(&mut self) -> String {
        let mut result = String::new();
        loop {
            let token = self
                .TryConsume(TokenType::kChar)
                .or_else(|| self.TryConsume(TokenType::kEscapedChar));
            match token {
                Some(token) => result.push_str(token.value),
                None => return result,
            }
        }
    }

    // parse.cc:97-99.
    fn AppendToPendingFixedValue(&mut self, token_value: &str) {
        self.pending_fixed_value_.push_str(token_value);
    }

    // parse.cc:103-116.
    fn MaybeAddPartFromPendingFixedValue(&mut self) -> Result<(), String> {
        if self.pending_fixed_value_.is_empty() {
            return Ok(());
        }
        let pending = std::mem::take(&mut self.pending_fixed_value_);
        let encoded = (self.encode_callback_)(&pending)?;
        self.part_list_
            .push(Part::NewFixed(PartType::kFixed, encoded, Modifier::kNone));
        Ok(())
    }

    // parse.cc:119-237 AddPart.
    fn AddPart(
        &mut self,
        prefix: String,
        name_token: Option<Token<'a>>,
        regex_or_wildcard_token: Option<Token<'a>>,
        suffix: String,
        modifier_token: Option<Token<'a>>,
    ) -> Result<(), String> {
        let modifier = match modifier_token {
            None => Modifier::kNone,
            Some(token) => match token.value.as_bytes().first() {
                Some(b'?') => Modifier::kOptional,
                Some(b'*') => Modifier::kZeroOrMore,
                Some(b'+') => Modifier::kOneOrMore,
                _ => {
                    debug_assert!(false, "modifier token {:?}", token.value);
                    Modifier::kNone
                }
            },
        };

        // A `{ ... }` grouping containing only fixed text joins the pending
        // value.
        if name_token.is_none() && regex_or_wildcard_token.is_none() && modifier == Modifier::kNone {
            self.AppendToPendingFixedValue(&prefix);
            return Ok(());
        }

        self.MaybeAddPartFromPendingFixedValue()?;

        // A fixed string grouping with a modifier; e.g. "{foo}?". An empty
        // "{}" adds no part.
        if name_token.is_none() && regex_or_wildcard_token.is_none() {
            debug_assert!(suffix.is_empty());
            if prefix.is_empty() {
                return Ok(());
            }
            let encoded = (self.encode_callback_)(&prefix)?;
            self.part_list_.push(Part::NewFixed(PartType::kFixed, encoded, modifier));
            return Ok(());
        }

        // The regex value: a kRegex token's, the full wildcard for `*`, or
        // the segment wildcard for a lone kName token.
        let mut regex_value = match regex_or_wildcard_token {
            None => self.segment_wildcard_regex_.clone(),
            Some(token) if token.type_ == TokenType::kAsterisk => kFullWildcardRegex.to_owned(),
            Some(token) => token.value.to_owned(),
        };

        let mut type_ = PartType::kRegex;
        if regex_value == self.segment_wildcard_regex_ {
            type_ = PartType::kSegmentWildcard;
            regex_value.clear();
        } else if regex_value == kFullWildcardRegex {
            type_ = PartType::kFullWildcard;
            regex_value.clear();
        }

        // Every matching part has a name: the kName token's, or a numeric
        // key.
        let name = match (name_token, regex_or_wildcard_token) {
            (Some(token), _) => token.value.to_owned(),
            (None, Some(_)) => self.GenerateKey(),
            (None, None) => String::new(),
        };

        if !self.name_set_.insert(name.clone()) {
            return Err(format!(
                "Duplicate group name '{}' at index {}.",
                name, self.token_list_[self.index_].index
            ));
        }

        let prefix = (self.encode_callback_)(&prefix)?;
        let suffix = (self.encode_callback_)(&suffix)?;

        // The prefix and suffix are encoded; the regex value is not, since
        // encoding could change its meaning.
        self.part_list_
            .push(Part::New(type_, name, prefix, regex_value, suffix, modifier));
        Ok(())
    }

    fn TakeAsPattern(self) -> Pattern {
        Pattern::new(self.part_list_, self.options_, self.segment_wildcard_regex_)
    }

    // parse.cc:247.
    fn GenerateKey(&mut self) -> String {
        let key = self.next_key_.to_string();
        self.next_key_ += 1;
        key
    }
}

/// parse.cc:283-422 Parse: the pattern string to a Pattern, every plain
/// text part validated and encoded by `encode_callback`.
pub fn Parse(pattern: &str, encode_callback: EncodeCallback<'_>, options: &Options) -> Result<Pattern, String> {
    let token_list = Tokenize(pattern, TokenizePolicy::kStrict)?;

    let mut state = State::new(token_list, encode_callback, options.clone());

    while state.HasMoreTokens() {
        // Look for the sequence: <prefix char><name><regex><modifier>.
        let char_token = state.TryConsume(TokenType::kChar);
        let name_token = state.TryConsume(TokenType::kName);
        let mut regex_or_wildcard_token = state.TryConsume(TokenType::kRegex);

        // A `*` stands for an unnamed "(.*)" regex token.
        if name_token.is_none() && regex_or_wildcard_token.is_none() {
            regex_or_wildcard_token = state.TryConsume(TokenType::kAsterisk);
        }

        if name_token.is_some() || regex_or_wildcard_token.is_some() {
            // Only characters in the prefix list are prefixes; a
            // kEscapedChar token never is.
            let mut prefix: &str = char_token.map_or("", |token| token.value);
            if !options.prefix_list.contains(prefix) {
                state.AppendToPendingFixedValue(prefix);
                prefix = "";
            }

            state.MaybeAddPartFromPendingFixedValue()?;

            let modifier_token = state.TryConsumeModifier();

            state.AddPart(
                prefix.to_owned(),
                name_token,
                regex_or_wildcard_token,
                String::new(),
                modifier_token,
            )?;
            continue;
        }

        // A fixed string of kChar or kEscapedChar tokens joins the pending
        // fixed value.
        let fixed_token = char_token.or_else(|| state.TryConsume(TokenType::kEscapedChar));
        if let Some(fixed_token) = fixed_token {
            state.AppendToPendingFixedValue(fixed_token.value);
            continue;
        }

        // Look for the sequence:
        //
        //  <open><char prefix><name><regex><char suffix><close><modifier>
        if state.TryConsume(TokenType::kOpen).is_some() {
            let prefix = state.ConsumeText();
            let name_token = state.TryConsume(TokenType::kName);
            let mut regex_or_wildcard_token = state.TryConsume(TokenType::kRegex);

            if name_token.is_none() && regex_or_wildcard_token.is_none() {
                regex_or_wildcard_token = state.TryConsume(TokenType::kAsterisk);
            }

            let suffix = state.ConsumeText();

            state.MustConsume(TokenType::kClose)?;

            let modifier_token = state.TryConsumeModifier();

            state.AddPart(prefix, name_token, regex_or_wildcard_token, suffix, modifier_token)?;
            continue;
        }

        // The end of the pattern: flush the pending text.
        state.MaybeAddPartFromPendingFixedValue()?;

        // No token the syntax allows: this must be the end of the token
        // list, else a syntax error.
        state.MustConsume(TokenType::kEnd)?;
    }

    Ok(state.TakeAsPattern())
}
