//! net/cookies/parsed_cookie.cc: the Set-Cookie / document.cookie line
//! tokenizer (RFC 6265bis section 5.2).

use super::canonical_cookie::CookieSameSite;

// parsed_cookie.cc:62-77
const kPathTokenName: &str = "path";
const kDomainTokenName: &str = "domain";
const kExpiresTokenName: &str = "expires";
const kMaxAgeTokenName: &str = "max-age";
const kSecureTokenName: &str = "secure";
const kHttpOnlyTokenName: &str = "httponly";
const kSameSiteTokenName: &str = "samesite";
const kPriorityTokenName: &str = "priority";
const kPartitionedTokenName: &str = "partitioned";

// parsed_cookie.h:27-30
const kMaxCookieNamePlusValueSize: usize = 4096;
const kMaxCookieAttributeValueSize: usize = 1024;

fn IsWhitespace(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// net/http/http_util.h `HttpUtil::IsControlChar`.
fn IsControlChar(c: u8) -> bool {
    c <= 0x1F || c == 0x7F
}

#[derive(Clone, Debug, Default)]
pub struct ParsedCookie {
    pairs: Vec<(String, String)>,
    path_index: usize,
    domain_index: usize,
    expires_index: usize,
    maxage_index: usize,
    secure_index: usize,
    httponly_index: usize,
    same_site_index: usize,
    priority_index: usize,
    partitioned_index: usize,
}

impl ParsedCookie {
    /// parsed_cookie.cc:179-197.
    pub fn new(cookie_line: &str) -> Self {
        let mut cookie = Self::default();
        cookie.ParseTokenValuePairs(cookie_line.as_bytes());
        if cookie.IsValid() {
            cookie.SetupAttributes();
        }
        cookie
    }

    /// parsed_cookie.cc:201-203.
    pub fn IsValid(&self) -> bool {
        !self.pairs.is_empty()
    }
    pub fn Name(&self) -> &str {
        &self.pairs[0].0
    }
    pub fn Value(&self) -> &str {
        &self.pairs[0].1
    }
    fn Attribute(&self, index: usize) -> Option<&str> {
        (index != 0).then(|| self.pairs[index].1.as_str())
    }
    pub fn Path(&self) -> Option<&str> {
        self.Attribute(self.path_index)
    }
    pub fn Domain(&self) -> Option<&str> {
        self.Attribute(self.domain_index)
    }
    pub fn Expires(&self) -> Option<&str> {
        self.Attribute(self.expires_index)
    }
    pub fn MaxAge(&self) -> Option<&str> {
        self.Attribute(self.maxage_index)
    }
    pub fn IsSecure(&self) -> bool {
        self.secure_index != 0
    }
    pub fn IsHttpOnly(&self) -> bool {
        self.httponly_index != 0
    }
    pub fn IsPartitioned(&self) -> bool {
        self.partitioned_index != 0
    }
    pub fn HasPriority(&self) -> bool {
        self.priority_index != 0
    }
    /// parsed_cookie.cc:205-210 with cookie_constants.cc
    /// StringToCookieSameSite: an unrecognized value is UNSPECIFIED.
    pub fn SameSite(&self) -> CookieSameSite {
        let Some(value) = self.Attribute(self.same_site_index) else {
            return CookieSameSite::Unspecified;
        };
        if value.eq_ignore_ascii_case("none") {
            CookieSameSite::NoRestriction
        } else if value.eq_ignore_ascii_case("lax") {
            CookieSameSite::LaxMode
        } else if value.eq_ignore_ascii_case("strict") {
            CookieSameSite::StrictMode
        } else {
            CookieSameSite::Unspecified
        }
    }

    /// parsed_cookie.cc:339-348.
    fn FindFirstTerminator(s: &[u8]) -> usize {
        s.iter()
            .position(|c| matches!(c, b'\n' | b'\r' | 0))
            .unwrap_or(s.len())
    }

    /// parsed_cookie.cc:351-385. Returns the token's [start, end).
    fn ParseToken(s: &[u8], it: &mut usize, end: usize) -> Option<(usize, usize)> {
        // Seek past any whitespace before the "token" (the name).
        while *it != end && IsWhitespace(s[*it]) {
            *it += 1;
        }
        if *it == end {
            return None; // No token, whitespace or empty.
        }
        let token_start = *it;
        // Seek over the token, to the token separator.
        while *it != end && s[*it] != b';' && s[*it] != b'=' {
            *it += 1;
        }
        let token_real_end = *it;
        let mut token_end = *it;
        // Ignore any whitespace between the token and the token separator.
        if *it != token_start {
            let mut back = *it - 1;
            while back != token_start && IsWhitespace(s[back]) {
                back -= 1;
            }
            token_end = back + 1;
        }
        *it = token_real_end;
        Some((token_start, token_end))
    }

    /// parsed_cookie.cc:388-414. Returns the value's [start, end).
    fn ParseValue(s: &[u8], it: &mut usize, end: usize) -> (usize, usize) {
        // Seek past any whitespace that might be in-between the token and value.
        while *it != end && IsWhitespace(s[*it]) {
            *it += 1;
        }
        let value_start = *it;
        // Just look for ';' to terminate ('=' allowed).
        while *it != end && s[*it] != b';' {
            *it += 1;
        }
        let mut value_end = *it;
        // Ignore any unwanted whitespace after the value.
        if value_end != value_start {
            let mut back = value_end - 1;
            while back != value_start && IsWhitespace(s[back]) {
                back -= 1;
            }
            value_end = back + 1;
        }
        (value_start, value_end)
    }

    /// parsed_cookie.cc:441-464.
    fn IsValidCookieName(name: &str) -> bool {
        !name
            .bytes()
            .any(|c| IsControlChar(c) || c == b';' || c == b'=')
    }

    /// parsed_cookie.cc:467-490.
    fn IsValidCookieValue(value: &str) -> bool {
        !value.bytes().any(|c| IsControlChar(c) || c == b';')
    }

    /// parsed_cookie.cc:505-544.
    fn IsValidCookieNameValuePair(name: &str, value: &str) -> bool {
        // Ignore cookies with neither name nor value.
        if name.is_empty() && value.is_empty() {
            return false;
        }
        // Enforce a length limit for name + value per RFC6265bis.
        if name.len() + value.len() > kMaxCookieNamePlusValueSize {
            return false;
        }
        // Ignore Set-Cookie directives containing control characters.
        Self::IsValidCookieName(name) && Self::IsValidCookieValue(value)
    }

    /// parsed_cookie.cc:559-693.
    fn ParseTokenValuePairs(&mut self, s: &[u8]) {
        let text = |start: usize, end: usize| String::from_utf8_lossy(&s[start..end]).into_owned();
        self.pairs.clear();
        let end = Self::FindFirstTerminator(s);
        // Block cookies that were truncated by control characters.
        if end < s.len() {
            return;
        }
        // Exit early for an empty cookie string.
        if end == 0 {
            return;
        }
        let mut it = 0;
        let mut pair_num = 0usize;
        while it != end {
            let token = match Self::ParseToken(s, &mut it, end) {
                Some(parsed) => parsed,
                None => {
                    // Allow first token to be treated as empty-key if
                    // unparsable.
                    if pair_num != 0 {
                        break;
                    }
                    // If parsing failed, start the value parsing at the very
                    // beginning.
                    (0, 0)
                }
            };
            let mut name;
            if it == end || s[it] != b'=' {
                // We have a token-value, we didn't have any token name.
                if pair_num == 0 {
                    // For the first time around, we want to treat single
                    // values as a value with an empty name. (Mozilla bug
                    // 169091.)
                    name = String::new();
                    it = token.0;
                } else {
                    // Any not-first attribute we want to treat a value as a
                    // name with an empty value ("secure;").
                    name = text(token.0, token.1);
                }
            } else {
                // We have a TOKEN=VALUE.
                name = text(token.0, token.1);
                it += 1; // Skip past the '='.
            }
            let (value_start, value_end) = Self::ParseValue(s, &mut it, end);
            let value = text(value_start, value_end);

            let mut ignore_pair = false;
            if pair_num == 0 {
                if !Self::IsValidCookieNameValuePair(&name, &value) {
                    self.pairs.clear();
                    break;
                }
            } else {
                // From RFC2109: "Attributes (names) (attr) are
                // case-insensitive."
                name.make_ascii_lowercase();
                if !Self::IsValidCookieName(&name) {
                    self.pairs.clear();
                    break;
                }
                // If the attribute value contains invalid characters, the
                // whole cookie should be ignored.
                if !Self::IsValidCookieValue(&value) {
                    self.pairs.clear();
                    break;
                }
                // If the attribute value is too large, it should be ignored.
                if value.len() > kMaxCookieAttributeValueSize {
                    ignore_pair = true;
                }
            }
            if !ignore_pair {
                self.pairs.push((name, value));
            }
            // We've processed a token/value pair, we're either at the end of
            // the string or a ValueSeparator like ';', which we want to skip.
            if it != end {
                it += 1;
            }
            pair_num += 1;
        }
    }

    /// parsed_cookie.cc:695-720. The last occurrence of an attribute wins.
    fn SetupAttributes(&mut self) {
        for i in 1..self.pairs.len() {
            let index = match self.pairs[i].0.as_str() {
                kPathTokenName => &mut self.path_index,
                kDomainTokenName => &mut self.domain_index,
                kExpiresTokenName => &mut self.expires_index,
                kMaxAgeTokenName => &mut self.maxage_index,
                kSecureTokenName => &mut self.secure_index,
                kHttpOnlyTokenName => &mut self.httponly_index,
                kSameSiteTokenName => &mut self.same_site_index,
                kPriorityTokenName => &mut self.priority_index,
                kPartitionedTokenName => &mut self.partitioned_index,
                // Some attribute we don't know or don't care about.
                _ => continue,
            };
            *index = i;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_name_value_and_attributes() {
        let cookie = ParsedCookie::new(" a = b ; Path=/x; SECURE; HttpOnly; SameSite=Lax; max-age=10");
        assert!(cookie.IsValid());
        assert_eq!(cookie.Name(), "a");
        assert_eq!(cookie.Value(), "b");
        assert_eq!(cookie.Path(), Some("/x"));
        assert!(cookie.IsSecure());
        assert!(cookie.IsHttpOnly());
        assert_eq!(cookie.SameSite(), CookieSameSite::LaxMode);
        assert_eq!(cookie.MaxAge(), Some("10"));
    }

    #[test]
    fn bare_token_is_nameless_value_and_controls_reject() {
        let cookie = ParsedCookie::new("AAA");
        assert!(cookie.IsValid());
        assert_eq!(cookie.Name(), "");
        assert_eq!(cookie.Value(), "AAA");
        assert!(!ParsedCookie::new("a=b\nc").IsValid());
        assert!(!ParsedCookie::new("").IsValid());
        assert!(!ParsedCookie::new("=").IsValid());
    }
}
