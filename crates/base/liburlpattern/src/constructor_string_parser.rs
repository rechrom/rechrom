//! third_party/liburlpattern/constructor_string_parser.h and
//! constructor_string_parser.cc: the URLPattern constructor string split
//! into its component pattern strings, over the lenient tokenizer.

use crate::tokenize::{Token, TokenType, Tokenize, TokenizePolicy};

/// constructor_string_parser.h:29-38 Result: the component pattern strings
/// found in the constructor string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConstructorStringParserResult<'a> {
    pub protocol: Option<&'a str>,
    pub username: Option<&'a str>,
    pub password: Option<&'a str>,
    pub hostname: Option<&'a str>,
    pub port: Option<&'a str>,
    pub pathname: Option<&'a str>,
    pub search: Option<&'a str>,
    pub hash: Option<&'a str>,
}

/// constructor_string_parser.h:58-70. The order matters: components follow
/// it (authority / username / password aside).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum StringParseState {
    kInit,
    kProtocol,
    kAuthority,
    kUsername,
    kPassword,
    kHostname,
    kPort,
    kPathname,
    kSearch,
    kHash,
    kDone,
}

type Skip = usize;

/// constructor_string_parser.h:27-180 ConstructorStringParser.
pub struct ConstructorStringParser<'a> {
    input_: &'a str,
    token_list_: Vec<Token<'a>>,
    result_: ConstructorStringParserResult<'a>,
    component_start_: usize,
    token_index_: usize,
    token_increment_: usize,
    group_depth_: i32,
    hostname_ipv6_bracket_depth_: i32,
    state_: StringParseState,
    should_treat_as_standard_url_: bool,
}

impl<'a> ConstructorStringParser<'a> {
    /// constructor_string_parser.cc:15-17.
    pub fn new(constructor_string: &'a str) -> Self {
        Self {
            input_: constructor_string,
            token_list_: Vec::new(),
            result_: ConstructorStringParserResult::default(),
            component_start_: 0,
            token_index_: 0,
            token_increment_: 1,
            group_depth_: 0,
            hostname_ipv6_bracket_depth_: 0,
            state_: StringParseState::kInit,
            should_treat_as_standard_url_: false,
        }
    }

    /// constructor_string_parser.h:55 GetResult.
    pub fn GetResult(&self) -> &ConstructorStringParserResult<'a> {
        &self.result_
    }

    /// constructor_string_parser.cc:19-263 Parse. `protocol_matches_special_scheme`
    /// is called with the protocol string of an absolute pattern and
    /// answers whether the protocol component compiled from it matches a
    /// special scheme.
    pub fn Parse(
        &mut self,
        protocol_matches_special_scheme: &mut dyn FnMut(&str) -> Result<bool, String>,
    ) -> Result<(), String> {
        debug_assert_eq!(self.state_, StringParseState::kInit);
        debug_assert_eq!(self.token_index_, 0);

        // The lenient tokenizer does not fail.
        self.token_list_ = Tokenize(self.input_, TokenizePolicy::kLenient)?;

        // Iterate through the tokens, updating the state machine.
        while self.token_index_ < self.token_list_.len() {
            // Reset back to the default increment.
            self.token_increment_ = 1;

            // The last token is always kEnd.
            if self.token_list_[self.token_index_].type_ == TokenType::kEnd {
                // No protocol terminator: still relative. Determine the first
                // component of the relative URL.
                if self.state_ == StringParseState::kInit {
                    self.Rewind();

                    // `?` starts a relative search, `#` a relative hash,
                    // anything else a relative pathname; the following
                    // components are initialized to the empty string.
                    if self.IsHashPrefix() {
                        self.ChangeState(StringParseState::kHash, 1);
                    } else if self.IsSearchPrefix() {
                        self.ChangeState(StringParseState::kSearch, 1);
                    } else {
                        self.ChangeState(StringParseState::kPathname, 0);
                    }
                    self.token_index_ += self.token_increment_;
                    continue;
                }
                // No `@`: no username and password; process as a hostname.
                else if self.state_ == StringParseState::kAuthority {
                    self.RewindAndSetState(StringParseState::kHostname);
                    self.token_index_ += self.token_increment_;
                    continue;
                }

                self.ChangeState(StringParseState::kDone, 0);
                break;
            }

            // A component may not end inside a `{ }` grouping: skip the
            // tokens within it.
            if self.IsGroupOpen() {
                self.group_depth_ += 1;
                self.token_index_ += self.token_increment_;
                continue;
            }

            if self.group_depth_ > 0 {
                if self.IsGroupClose() {
                    self.group_depth_ -= 1;
                } else {
                    self.token_index_ += self.token_increment_;
                    continue;
                }
            }

            match self.state_ {
                StringParseState::kInit => {
                    if self.IsProtocolSuffix() {
                        // Expect the start of an absolute URL.
                        self.RewindAndSetState(StringParseState::kProtocol);
                    }
                }

                StringParseState::kProtocol => {
                    // The end of the protocol component.
                    if self.IsProtocolSuffix() {
                        let protocol = self.MakeComponentString();
                        self.should_treat_as_standard_url_ = protocol_matches_special_scheme(protocol)?;

                        // By default a "cannot-be-a-base-URL" ("path" URL):
                        // straight to the pathname.
                        let mut next_state = StringParseState::kPathname;
                        let mut skip: Skip = 1;

                        // Authority slashes like `https://` lead to the
                        // authority section.
                        if self.NextIsAuthoritySlashes() {
                            next_state = StringParseState::kAuthority;
                            skip = 3;
                        }
                        // A special protocol without slashes is still a
                        // "standard" URL.
                        else if self.should_treat_as_standard_url_ {
                            next_state = StringParseState::kAuthority;
                        }

                        self.ChangeState(next_state, skip);
                    }
                }

                StringParseState::kAuthority => {
                    // An identity `<username>:<password>@<hostname>`: go to
                    // the username state at the `@`.
                    if self.IsIdentityTerminator() {
                        self.RewindAndSetState(StringParseState::kUsername);
                    }
                    // Stop looking for `@` at the start of the pathname,
                    // search or hash.
                    else if self.IsPathnameStart() || self.IsSearchPrefix() || self.IsHashPrefix() {
                        self.RewindAndSetState(StringParseState::kHostname);
                    }
                }

                StringParseState::kUsername => {
                    if self.IsPasswordPrefix() {
                        self.ChangeState(StringParseState::kPassword, 1);
                    } else if self.IsIdentityTerminator() {
                        self.ChangeState(StringParseState::kHostname, 1);
                    }
                }

                StringParseState::kPassword => {
                    if self.IsIdentityTerminator() {
                        self.ChangeState(StringParseState::kHostname, 1);
                    }
                }

                StringParseState::kHostname => {
                    // Track IPv6 address brackets.
                    if self.IsIPv6Open() {
                        self.hostname_ipv6_bracket_depth_ += 1;
                    } else if self.IsIPv6Close() {
                        self.hostname_ipv6_bracket_depth_ -= 1;
                    }
                    // `:` starts the port, except inside an IPv6 address.
                    else if self.IsPortPrefix() && self.hostname_ipv6_bracket_depth_ == 0 {
                        self.ChangeState(StringParseState::kPort, 1);
                    } else if self.IsPathnameStart() {
                        self.ChangeState(StringParseState::kPathname, 0);
                    } else if self.IsSearchPrefix() {
                        self.ChangeState(StringParseState::kSearch, 1);
                    } else if self.IsHashPrefix() {
                        self.ChangeState(StringParseState::kHash, 1);
                    }
                }

                StringParseState::kPort => {
                    if self.IsPathnameStart() {
                        self.ChangeState(StringParseState::kPathname, 0);
                    } else if self.IsSearchPrefix() {
                        self.ChangeState(StringParseState::kSearch, 1);
                    } else if self.IsHashPrefix() {
                        self.ChangeState(StringParseState::kHash, 1);
                    }
                }

                StringParseState::kPathname => {
                    if self.IsSearchPrefix() {
                        self.ChangeState(StringParseState::kSearch, 1);
                    } else if self.IsHashPrefix() {
                        self.ChangeState(StringParseState::kHash, 1);
                    }
                }

                StringParseState::kSearch => {
                    if self.IsHashPrefix() {
                        self.ChangeState(StringParseState::kHash, 1);
                    }
                }

                StringParseState::kHash => {
                    // Just looking for the end.
                }

                StringParseState::kDone => {
                    debug_assert!(false, "ConstructorStringParser ran past kDone");
                }
            }

            self.token_index_ += self.token_increment_;
        }

        // A hostname without a port means the default port: so that
        // https://example.com/* does not match https://example.com:8443/.
        if self.result_.hostname.is_some() && self.result_.port.is_none() {
            self.result_.port = Some("");
        }
        Ok(())
    }

    // constructor_string_parser.cc:265-337 ChangeState: store the current
    // state's component, default the skipped components, then move to
    // `new_state`.
    fn ChangeState(&mut self, new_state: StringParseState, skip: Skip) {
        match self.state_ {
            StringParseState::kInit | StringParseState::kAuthority => {}
            StringParseState::kProtocol => self.result_.protocol = Some(self.MakeComponentString()),
            StringParseState::kUsername => self.result_.username = Some(self.MakeComponentString()),
            StringParseState::kPassword => self.result_.password = Some(self.MakeComponentString()),
            StringParseState::kHostname => self.result_.hostname = Some(self.MakeComponentString()),
            StringParseState::kPort => self.result_.port = Some(self.MakeComponentString()),
            StringParseState::kPathname => self.result_.pathname = Some(self.MakeComponentString()),
            StringParseState::kSearch => self.result_.search = Some(self.MakeComponentString()),
            StringParseState::kHash => self.result_.hash = Some(self.MakeComponentString()),
            StringParseState::kDone => debug_assert!(false, "ChangeState from kDone"),
        }

        if self.state_ != StringParseState::kInit && new_state != StringParseState::kDone {
            // A skipped component followed by a present later component
            // gets its default value explicitly.
            if self.state_ < StringParseState::kHostname
                && new_state > StringParseState::kHostname
                && self.result_.hostname.is_none()
            {
                self.result_.hostname = Some("");
            }
            if self.state_ < StringParseState::kPort
                && new_state > StringParseState::kPort
                && self.result_.port.is_none()
            {
                self.result_.port = Some("");
            }
            if self.state_ < StringParseState::kPathname
                && new_state > StringParseState::kPathname
                && self.result_.pathname.is_none()
            {
                self.result_.pathname = Some(if self.should_treat_as_standard_url_ { "/" } else { "" });
            }
            if self.state_ < StringParseState::kSearch
                && new_state > StringParseState::kSearch
                && self.result_.search.is_none()
            {
                self.result_.search = Some("");
            }
        }

        self.ChangeStateWithoutSettingComponent(new_state, skip);
    }

    // constructor_string_parser.cc:339-354.
    fn ChangeStateWithoutSettingComponent(&mut self, new_state: StringParseState, skip: Skip) {
        self.state_ = new_state;
        // The first token of the next component.
        self.component_start_ = self.token_index_ + skip;
        // The skip already moves to the next component's start.
        self.token_index_ += skip;
        self.token_increment_ = 0;
    }

    // constructor_string_parser.cc:356-359.
    fn Rewind(&mut self) {
        self.token_index_ = self.component_start_;
        self.token_increment_ = 0;
    }

    // constructor_string_parser.cc:361-364.
    fn RewindAndSetState(&mut self, new_state: StringParseState) {
        self.Rewind();
        self.state_ = new_state;
    }

    // constructor_string_parser.cc:366-373: the token at `index`, or the
    // final kEnd token when out of bounds.
    fn SafeToken(&self, index: usize) -> &Token<'a> {
        if index < self.token_list_.len() {
            return &self.token_list_[index];
        }
        debug_assert!(!self.token_list_.is_empty());
        debug_assert_eq!(self.token_list_.last().unwrap().type_, TokenType::kEnd);
        self.token_list_.last().unwrap()
    }

    // constructor_string_parser.cc:375-381.
    fn IsNonSpecialPatternChar(&self, index: usize, value: &str) -> bool {
        let token = self.SafeToken(index);
        token.value == value
            && matches!(
                token.type_,
                TokenType::kChar | TokenType::kEscapedChar | TokenType::kInvalidChar
            )
    }

    fn IsProtocolSuffix(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_, ":")
    }

    fn NextIsAuthoritySlashes(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_ + 1, "/")
            && self.IsNonSpecialPatternChar(self.token_index_ + 2, "/")
    }

    fn IsIdentityTerminator(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_, "@")
    }

    fn IsPasswordPrefix(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_, ":")
    }

    fn IsPortPrefix(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_, ":")
    }

    fn IsPathnameStart(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_, "/")
    }

    // constructor_string_parser.cc:408-448 IsSearchPrefix: a `?` modifier
    // token is the search prefix only where a modifier would be invalid,
    // i.e. not right after a matching group.
    fn IsSearchPrefix(&self) -> bool {
        if self.IsNonSpecialPatternChar(self.token_index_, "?") {
            return true;
        }

        if self.token_list_[self.token_index_].value != "?" {
            return false;
        }

        debug_assert_eq!(self.SafeToken(self.token_index_).type_, TokenType::kOtherModifier);

        // At index zero the C++ index wraps around and SafeToken() returns
        // the kEnd token.
        let previous_token = match self.token_index_.checked_sub(1) {
            Some(previous) => self.SafeToken(previous),
            None => self.SafeToken(usize::MAX),
        };
        !matches!(
            previous_token.type_,
            TokenType::kName | TokenType::kRegex | TokenType::kClose | TokenType::kAsterisk
        )
    }

    fn IsHashPrefix(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_, "#")
    }

    fn IsGroupOpen(&self) -> bool {
        self.token_list_[self.token_index_].type_ == TokenType::kOpen
    }

    fn IsGroupClose(&self) -> bool {
        self.token_list_[self.token_index_].type_ == TokenType::kClose
    }

    fn IsIPv6Open(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_, "[")
    }

    fn IsIPv6Close(&self) -> bool {
        self.IsNonSpecialPatternChar(self.token_index_, "]")
    }

    // constructor_string_parser.cc:470-482: the input between
    // `component_start_` and the current token.
    fn MakeComponentString(&self) -> &'a str {
        debug_assert!(self.token_index_ < self.token_list_.len());
        let token = &self.token_list_[self.token_index_];
        let component_char_start = self.SafeToken(self.component_start_).index;
        debug_assert!(component_char_start <= self.input_.len());
        debug_assert!(token.index >= component_char_start);
        let input = self.input_;
        &input[component_char_start..token.index]
    }
}
