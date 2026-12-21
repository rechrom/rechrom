//! third_party/liburlpattern/tokenize.h and tokenize.cc: a translation of
//! path-to-regexp's lexer
//! (https://github.com/pillarjs/path-to-regexp/blob/125c43e6481f68cc771a5af22b914acdb8c5ba1f/src/index.ts#L4-L124).

use crate::utils::IsNameCodepoint;

/// tokenize.h:18-50.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenType {
    /// Open a scope with a '{'.
    kOpen,
    /// Close a scope with a '}'.
    kClose,
    /// A regular expression group like '(...)'.
    kRegex,
    /// A named group like ':foo'.
    kName,
    /// A single character.
    kChar,
    /// The '\' escape character.
    kEscapedChar,
    /// A '+' or '?' modifier.
    kOtherModifier,
    /// A '*' character which can be a wildcard or modifier.
    kAsterisk,
    /// The end of the token stream.
    kEnd,
    /// A character that is not valid in a properly formed pattern; only
    /// generated with TokenizePolicy::kLenient.
    kInvalidChar,
}

/// tokenize.cc:319-342 TokenTypeToString.
pub fn TokenTypeToString(type_: TokenType) -> &'static str {
    match type_ {
        TokenType::kOpen => "'{'",
        TokenType::kClose => "'}'",
        TokenType::kRegex => "regex group",
        TokenType::kName => "named group",
        TokenType::kChar => "character",
        TokenType::kEscapedChar => "escaped character",
        TokenType::kOtherModifier => "modifier",
        TokenType::kAsterisk => "asterisk",
        TokenType::kEnd => "end of pattern",
        TokenType::kInvalidChar => "invalid character",
    }
}

/// tokenize.h:55-69: one lexical token, referencing its pattern.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token<'a> {
    pub type_: TokenType,
    /// Byte index of the start of this token in the original pattern.
    pub index: usize,
    /// The value of the token (empty for kEnd).
    pub value: &'a str,
}

/// tokenize.h:71-85.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenizePolicy {
    /// Problems found during tokenization are errors.
    kStrict,
    /// Problems become kInvalidChar tokens and tokenization continues.
    kLenient,
}

fn IsASCII(c: char) -> bool {
    // https://infra.spec.whatwg.org/#ascii-code-point
    (c as u32) <= 0x7f
}

// tokenize.cc:30-315.
struct Tokenizer<'a> {
    pattern_: &'a str,
    policy_: TokenizePolicy,
    token_list_: Vec<Token<'a>>,
    status_: Option<String>,
    // The "current" byte index, updated when a token is committed.
    index_: usize,
    // The index of the code point to be read next (U8_NEXT's in / out).
    next_index_: usize,
    codepoint_: char,
}

impl<'a> Tokenizer<'a> {
    fn new(pattern: &'a str, policy: TokenizePolicy) -> Self {
        Self {
            pattern_: pattern,
            policy_: policy,
            token_list_: Vec::with_capacity(pattern.len()),
            status_: None,
            index_: 0,
            next_index_: 0,
            codepoint_: '\0',
        }
    }

    fn Tokenize(mut self) -> Result<Vec<Token<'a>>, String> {
        let size = self.pattern_.len();
        while self.index_ < size {
            if let Some(status) = self.status_.take() {
                return Err(status);
            }

            self.NextAt(self.index_);
            if self.codepoint_ == '*' {
                self.AddTokenHere(TokenType::kAsterisk);
                continue;
            }

            if self.codepoint_ == '+' || self.codepoint_ == '?' {
                self.AddTokenHere(TokenType::kOtherModifier);
                continue;
            }

            // Escape sequences always escape a single following character at
            // the level of the pattern.
            if self.codepoint_ == '\\' {
                if self.index_ == size - 1 {
                    let message = format!("Trailing escape character at index {}.", self.index_);
                    self.ErrorHere(message);
                    continue;
                }
                let escaped_i = self.next_index_;
                self.Next();
                self.AddTokenTo(TokenType::kEscapedChar, self.next_index_, escaped_i);
                continue;
            }

            if self.codepoint_ == '{' {
                self.AddTokenHere(TokenType::kOpen);
                continue;
            }

            if self.codepoint_ == '}' {
                self.AddTokenHere(TokenType::kClose);
                continue;
            }

            if self.codepoint_ == ':' {
                let mut pos = self.next_index_;
                let name_start = pos;

                // Iterate over codepoints until we find the first non-name
                // codepoint.
                while pos < size {
                    self.NextAt(pos);
                    if !IsNameCodepoint(self.codepoint_, pos == name_start) {
                        break;
                    }
                    pos = self.next_index_;
                }

                if pos <= name_start {
                    let message = format!("Missing parameter name at index {}.", self.index_);
                    self.Error(message, name_start, self.index_);
                    continue;
                }

                self.AddTokenTo(TokenType::kName, pos, name_start);
                continue;
            }

            if self.codepoint_ == '(' {
                let mut paren_nesting: usize = 1;
                let mut j = self.next_index_;
                let regex_start = self.next_index_;
                let mut error = false;

                while j < size {
                    self.NextAt(j);

                    if !IsASCII(self.codepoint_) {
                        let message = format!(
                            "Invalid non-ASCII character 0x{:02x} at index {}.",
                            self.codepoint_ as u32, j
                        );
                        self.Error(message, regex_start, self.index_);
                        error = true;
                        break;
                    }
                    if j == regex_start && self.codepoint_ == '?' {
                        let message = format!("Regex cannot start with '?' at index {j}");
                        self.Error(message, regex_start, self.index_);
                        error = true;
                        break;
                    }

                    // This escape processing only handles single character
                    // escapes since we only need to understand escaped paren
                    // characters for our state processing. The escape `\`
                    // character is propagated to the embedded regex
                    // expression.
                    if self.codepoint_ == '\\' {
                        if j == size - 1 {
                            let message = format!("Trailing escape character at index {j}.");
                            self.Error(message, regex_start, self.index_);
                            error = true;
                            break;
                        }
                        let escaped_j = self.next_index_;
                        self.Next();
                        if !IsASCII(self.codepoint_) {
                            let message = format!(
                                "Invalid non-ASCII character 0x{:02x} at index {}.",
                                self.codepoint_ as u32, escaped_j
                            );
                            self.Error(message, regex_start, self.index_);
                            error = true;
                            break;
                        }
                        j = self.next_index_;
                        continue;
                    }

                    if self.codepoint_ == ')' {
                        paren_nesting -= 1;
                        if paren_nesting == 0 {
                            j = self.next_index_;
                            break;
                        }
                    } else if self.codepoint_ == '(' {
                        paren_nesting += 1;
                        if j == size - 1 {
                            let message = format!("Unbalanced regex at index {j}.");
                            self.Error(message, regex_start, self.index_);
                            error = true;
                            break;
                        }
                        let tmp_j = self.next_index_;
                        self.Next();
                        // Require the first character after an open paren to
                        // be `?`. This permits assertions, named capture
                        // groups and non-capturing groups, but blocks unnamed
                        // capture groups.
                        if self.codepoint_ != '?' {
                            let message =
                                format!("Unnamed capturing groups are not allowed at index {tmp_j}.");
                            self.Error(message, regex_start, self.index_);
                            error = true;
                            break;
                        }
                        self.next_index_ = tmp_j;
                    }

                    j = self.next_index_;
                }

                if error {
                    continue;
                }

                if paren_nesting != 0 {
                    let message = format!("Unbalanced regex at index {}.", self.index_);
                    self.Error(message, regex_start, self.index_);
                    continue;
                }

                let regex_length = j - regex_start - 1;
                if regex_length == 0 {
                    let message = format!("Missing regex at index {}.", self.index_);
                    self.Error(message, regex_start, self.index_);
                    continue;
                }

                self.AddToken(TokenType::kRegex, j, regex_start, regex_length);
                continue;
            }

            self.AddTokenHere(TokenType::kChar);
        }

        if let Some(status) = self.status_.take() {
            return Err(status);
        }

        let end = self.index_;
        self.AddTokenTo(TokenType::kEnd, end, end);

        Ok(self.token_list_)
    }

    // tokenize.cc:247-251 Next: read the code point at `next_index_` into
    // `codepoint_` and advance `next_index_` past it.
    fn Next(&mut self) {
        let c = self.pattern_[self.next_index_..]
            .chars()
            .next()
            .expect("Next() inside the pattern");
        self.codepoint_ = c;
        self.next_index_ += c.len_utf8();
    }

    // tokenize.cc:257-260 NextAt.
    fn NextAt(&mut self, index: usize) {
        self.next_index_ = index;
        self.Next();
    }

    // tokenize.cc:265-272: a token of `type_` whose value is `value_length`
    // bytes at `value_pos`; `index_` moves to `next_pos`.
    fn AddToken(&mut self, type_: TokenType, next_pos: usize, value_pos: usize, value_length: usize) {
        let pattern = self.pattern_;
        self.token_list_.push(Token {
            type_,
            index: self.index_,
            value: &pattern[value_pos..value_pos + value_length],
        });
        self.index_ = next_pos;
    }

    // tokenize.cc:278-280.
    fn AddTokenTo(&mut self, type_: TokenType, next_pos: usize, value_pos: usize) {
        self.AddToken(type_, next_pos, value_pos, next_pos - value_pos);
    }

    // tokenize.cc:286.
    fn AddTokenHere(&mut self, type_: TokenType) {
        let (next, index) = (self.next_index_, self.index_);
        self.AddTokenTo(type_, next, index);
    }

    // tokenize.cc:288-293.
    fn Error(&mut self, message: String, next_pos: usize, value_pos: usize) {
        if self.policy_ == TokenizePolicy::kLenient {
            self.AddTokenTo(TokenType::kInvalidChar, next_pos, value_pos);
        } else {
            self.status_ = Some(message);
        }
    }

    // tokenize.cc:295.
    fn ErrorHere(&mut self, message: String) {
        let (next, index) = (self.next_index_, self.index_);
        self.Error(message, next, index);
    }
}

/// tokenize.cc:351-356 Tokenize: split `pattern` into a list of tokens.
pub fn Tokenize(pattern: &str, policy: TokenizePolicy) -> Result<Vec<Token<'_>>, String> {
    Tokenizer::new(pattern, policy).Tokenize()
}
