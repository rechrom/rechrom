//! URLPattern component canonicalization: Blink core/url_pattern/
//! url_pattern_dummy_url_canon.cc at 6c1d401f, the path Chromium takes by
//! default (features.cc kURLPatternDummyURLCanonicalization is
//! FEATURE_ENABLED_BY_DEFAULT, so url_pattern_canon.cc and
//! url_pattern_component.cc's GetEncodeCallback forward here). It
//! implements the URLPattern spec's encoding callbacks
//! (https://urlpattern.spec.whatwg.org/#canon-encoding-callbacks) by
//! setting the value on a dummy URL and reading it back.
//!
//! Blink's dummy URL is a KURL; Rechrom's URL record is the `url` crate's
//! `Url` (as `dom_url` maps KURL), whose setters are the URL Standard's.
//! KURL::SetPort (kurl.cc:658-684, digits prefix, the scheme's default
//! port removed) and url::CanonicalizePathUrlPath (the C0 control
//! percent-encode set) are translated directly. The `Result` error is the
//! TypeError message.

use url::Url;

// url_pattern_dummy_url_canon.cc:23-24.
#[allow(non_upper_case_globals)]
const kDummyUrlWithoutSchemeName: &str = "://dummy.invalid/";
#[allow(non_upper_case_globals)]
const kDummyUrl: &str = "https://dummy.invalid/";

/// url_pattern_canon.h ValueType: a pattern string (canonicalized later by
/// the encoding callbacks) or a URL component value.
#[allow(non_camel_case_types)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ValueType {
    kPattern,
    kURL,
}

fn DummyURL() -> Url {
    Url::parse(kDummyUrl).expect("the dummy URL parses")
}

// url_pattern_dummy_url_canon.cc:26-32 MaybeStripPrefix.
fn MaybeStripPrefix(value: &str, prefix: char) -> &str {
    value.strip_prefix(prefix).unwrap_or(value)
}

// url_pattern_dummy_url_canon.cc:34-40 MaybeStripSuffix.
fn MaybeStripSuffix(value: &str, suffix: char) -> &str {
    value.strip_suffix(suffix).unwrap_or(value)
}

// url_pattern_dummy_url_canon.cc:57-64 MaybeStripAfterFirstDelimiter.
fn MaybeStripAfterFirstDelimiter<'s>(value: &'s str, delimiters: &str) -> &'s str {
    match value.find(|c: char| delimiters.contains(c)) {
        Some(first_delim) => &value[..first_delim],
        None => value,
    }
}

// kurl.cc:471-473 RemoveUrlWhitespace (url::RemoveUrlWhitespace).
fn RemoveUrlWhitespace(input: &str) -> String {
    input.chars().filter(|c| !matches!(c, '\t' | '\n' | '\r')).collect()
}

/// components/url_pattern/url_pattern_util.cc:26-45
/// ContainsForbiddenHostnameCodePoint: the forbidden host code points the
/// Chromium URL parser permits (crbug.com/1065667#c18).
pub fn ContainsForbiddenHostnameCodePoint(input: &str, allow_ipv6_delimiters: bool) -> bool {
    if !allow_ipv6_delimiters {
        return input
            .chars()
            .any(|c| matches!(c, ' ' | '#' | ':' | '<' | '>' | '@' | '[' | ']' | '|'));
    }
    input.chars().any(|c| matches!(c, ' ' | '#' | '<' | '>' | '@' | '|'))
}

/// url/url_util.cc GetStandardSchemes: the standard ("special") schemes.
pub const STANDARD_SCHEMES: &[&str] = &["https", "http", "file", "ftp", "wss", "ws"];

/// url::IsStandard of `scheme`.
pub fn IsStandard(scheme: &str) -> bool {
    STANDARD_SCHEMES.iter().any(|standard| standard.eq_ignore_ascii_case(scheme))
}

/// url/url_util.cc DefaultPortForScheme: the default port of a scheme, if
/// it has one (url::PORT_UNSPECIFIED otherwise).
pub fn DefaultPortForScheme(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

// url_pattern_dummy_url_canon.cc:102-111 IsStandardProtocol.
fn IsStandardProtocol(protocol: &str) -> Option<bool> {
    if protocol.is_empty() {
        None
    } else {
        Some(IsStandard(protocol))
    }
}

// url::CanonicalizeScheme's validity: a non-empty scheme of ASCII
// alphanumerics, `+`, `-` and `.`; lowercased.
fn CanonicalizeScheme(input: &str) -> Option<String> {
    if input.is_empty() || !input.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    Some(input.to_ascii_lowercase())
}

// url_pattern_dummy_url_canon.cc:128-147.
fn CanonicalizeProtocolInternal(input: &str) -> Result<String, String> {
    if input.is_empty() {
        return Ok(String::new());
    }
    match Url::parse(&format!("{input}{kDummyUrlWithoutSchemeName}")) {
        // A single letter looks like a Windows drive to KURL and becomes a
        // file URL; canonicalizing 'a' must not return 'file'.
        Ok(dummy_url) if input.chars().count() == 1 && dummy_url.scheme() == "file" => {
            Ok(input.to_ascii_lowercase())
        }
        Ok(dummy_url) => Ok(dummy_url.scheme().to_owned()),
        Err(_) => Err(format!("Invalid protocol '{input}'.")),
    }
}

// url_pattern_dummy_url_canon.cc:149-162.
fn CanonicalizeUsernameInternal(input: &str) -> Result<String, String> {
    if input.is_empty() {
        return Ok(String::new());
    }
    let mut dummy_url = DummyURL();
    match dummy_url.set_username(input) {
        Ok(()) => Ok(dummy_url.username().to_owned()),
        Err(()) => Err(format!("Invalid username '{input}'.")),
    }
}

// url_pattern_dummy_url_canon.cc:164-177.
fn CanonicalizePasswordInternal(input: &str) -> Result<String, String> {
    if input.is_empty() {
        return Ok(String::new());
    }
    let mut dummy_url = DummyURL();
    match dummy_url.set_password(Some(input)) {
        Ok(()) => Ok(dummy_url.password().unwrap_or("").to_owned()),
        Err(()) => Err(format!("Invalid password '{input}'.")),
    }
}

// url_pattern_dummy_url_canon.cc:185-216. `allow_ipv6` serves the
// Canonicalize* functions, which see both IPv6 and other hostnames.
fn CanonicalizeHostnameInternal(input: &str, allow_ipv6: bool) -> Result<String, String> {
    if input.is_empty() {
        return Ok(String::new());
    }

    let stripped = MaybeStripAfterFirstDelimiter(input, "?/#");
    // url::CanonicalizeHost permits some illegal code points
    // (crbug.com/1065667); reject them here.
    if ContainsForbiddenHostnameCodePoint(stripped, allow_ipv6) {
        return Err(format!("Invalid hostname '{stripped}'."));
    }

    if stripped.is_empty() {
        return Ok(String::new());
    }

    // KURL::SetHost (kurl.cc:588-595): whitespace removed, the host part up
    // to the first `/`, `?`, `#` or `\` of a standard URL.
    let host = RemoveUrlWhitespace(stripped);
    let host = match host.find(|c: char| matches!(c, '/' | '?' | '#' | '\\')) {
        Some(end) => &host[..end],
        None => &host[..],
    };
    let mut dummy_url = DummyURL();
    match dummy_url.set_host(Some(host)) {
        Ok(()) => Ok(dummy_url.host_str().unwrap_or("").to_owned()),
        Err(_) => Err(format!("Invalid hostname '{input}'.")),
    }
}

// url_pattern_dummy_url_canon.cc:218-241: a light validation of IPv6
// hostname pattern pieces (the encoding callback may see `[` and `]`
// separately): hex digits, `[`, `]` and `:`, lowercased.
fn CanonicalizeIPv6HostnameInternal(input: &str) -> Result<String, String> {
    let mut result = String::with_capacity(input.len());
    for c in input.chars() {
        if !c.is_ascii_hexdigit() && c != '[' && c != ']' && c != ':' {
            return Err(format!("Invalid IPv6 hostname character '{c}' in '{input}'."));
        }
        result.push(c.to_ascii_lowercase());
    }
    Ok(result)
}

// kurl.cc:551-569 ParsePortFromString: the leading digits without leading
// zeros ("008080junk" is "8080", "000" is "0").
fn ParsePortFromString(value: &str) -> &str {
    let num_leading_digits = value.bytes().take_while(u8::is_ascii_digit).count();
    let mut num_leading_zeros = value.as_bytes()[..num_leading_digits]
        .iter()
        .take_while(|&&b| b == b'0')
        .count();
    // If all digits are zeros, the last one is significant.
    if num_leading_zeros == num_leading_digits && num_leading_zeros > 0 {
        num_leading_zeros -= 1;
    }
    &value[num_leading_zeros..num_leading_digits]
}

// url_pattern_dummy_url_canon.cc:243-268: the port set on a dummy URL of
// the non-special scheme "dummy" (so 443 is not removed as https's
// default) whose protocol is `protocol` when given (KURL::SetProtocol),
// read back (KURL::SetPort removes the scheme's default port).
fn CanonicalizePortInternal(protocol: &str, input: &str) -> Result<String, String> {
    if input.is_empty() {
        return Ok(String::new());
    }

    let mut scheme = "dummy".to_owned();
    if !protocol.is_empty() {
        // KURL::SetProtocol (kurl.cc:477-547): the part before any `:`.
        let new_protocol = protocol.split(':').next().unwrap_or("");
        match CanonicalizeScheme(new_protocol) {
            Some(canonical) => scheme = canonical,
            None => return Err(format!("Invalid protocol '{protocol}'.")),
        }
    }

    // KURL::SetPort(const String&) (kurl.cc:658-670).
    let port = RemoveUrlWhitespace(input);
    let parsed_port = ParsePortFromString(&port);
    if parsed_port.is_empty() {
        return Err(format!("Invalid port '{input}'."));
    }
    let port_value = match parsed_port.parse::<u32>() {
        Ok(value) if value <= u32::from(u16::MAX) => value as u16,
        _ => return Err(format!("Invalid port '{input}'.")),
    };
    // KURL::SetPort(uint16_t) (kurl.cc:672-684): the default port is
    // removed, which reads back as the null (empty) port.
    if DefaultPortForScheme(&scheme) == Some(port_value) {
        return Ok(String::new());
    }
    Ok(port_value.to_string())
}

// url/url_canon_pathurl.cc CanonicalizePathUrlPath: an opaque path keeps
// its characters except C0 controls, DEL and non-ASCII, which are
// percent-encoded as UTF-8.
fn CanonicalizePathUrlPath(input: &str) -> String {
    let mut output = String::with_capacity(input.len());
    for c in input.chars() {
        if (c as u32) < 0x20 || (c as u32) >= 0x7f {
            let mut buffer = [0u8; 4];
            for byte in c.encode_utf8(&mut buffer).bytes() {
                output.push_str(&format!("%{byte:02X}"));
            }
        } else {
            output.push(c);
        }
    }
    output
}

// url_pattern_dummy_url_canon.cc:270-320.
fn CanonicalizePathnameInternal(standard: bool, input: &str) -> Result<String, String> {
    if input.is_empty() {
        return Ok(String::new());
    }

    if !standard {
        return Ok(CanonicalizePathUrlPath(input));
    }

    // No leading slash is enforced (the same fixed pathname must match in
    // the constructor and in test()/exec()); without one, `/-` is prepended
    // so the canonicalization adds none, and removed again.
    let leading_slash = input.starts_with('/');
    let maybe_prepended_input = if leading_slash {
        input.to_owned()
    } else {
        format!("/-{input}")
    };

    let mut dummy_url = DummyURL();
    // KURL::SetPath (kurl.cc:770-778).
    dummy_url.set_path(&RemoveUrlWhitespace(&maybe_prepended_input));
    let canonicalized_path = dummy_url.path().to_owned();

    if !leading_slash {
        return match canonicalized_path.strip_prefix("/-") {
            Some(path) => Ok(path.to_owned()),
            None => Err(format!("Invalid pathname '{input}'.")),
        };
    }
    Ok(canonicalized_path)
}

// url_pattern_dummy_url_canon.cc:322-335 (KURL::SetQuery, kurl.cc:747-768:
// one leading `?` is dropped).
fn CanonicalizeSearchInternal(input: &str) -> Result<String, String> {
    if input.is_empty() {
        return Ok(String::new());
    }
    let query = RemoveUrlWhitespace(input);
    let query = query.strip_prefix('?').unwrap_or(&query);
    let mut dummy_url = DummyURL();
    dummy_url.set_query(Some(query));
    Ok(dummy_url.query().unwrap_or("").to_owned())
}

// url_pattern_dummy_url_canon.cc:337-350 (KURL::SetFragmentIdentifier).
fn CanonicalizeHashInternal(input: &str) -> Result<String, String> {
    if input.is_empty() {
        return Ok(String::new());
    }
    let mut dummy_url = DummyURL();
    dummy_url.set_fragment(Some(&RemoveUrlWhitespace(input)));
    Ok(dummy_url.fragment().unwrap_or("").to_owned())
}

/// url_pattern_dummy_url_canon.cc:353-367 CanonicalizeProtocol: an
/// optional `:` suffix is stripped for patterns and URLs.
pub fn CanonicalizeProtocol(input: &str, type_: ValueType) -> Result<String, String> {
    let stripped = MaybeStripSuffix(input, ':');
    if type_ == ValueType::kPattern {
        // Patterns are canonicalized during compilation by the encoding
        // callbacks.
        return Ok(stripped.to_owned());
    }
    CanonicalizeProtocolInternal(stripped)
}

/// url_pattern_dummy_url_canon.cc:369-397 CanonicalizeUsernameAndPassword:
/// the username and password (null when absent) for `username_out` /
/// `password_out`.
pub fn CanonicalizeUsernameAndPassword(
    username: Option<&str>,
    password: Option<&str>,
    type_: ValueType,
) -> Result<(Option<String>, Option<String>), String> {
    if type_ == ValueType::kPattern {
        return Ok((username.map(str::to_owned), password.map(str::to_owned)));
    }
    let username = CanonicalizeUsernameInternal(username.unwrap_or(""))?;
    let password = CanonicalizePasswordInternal(password.unwrap_or(""))?;
    Ok((Some(username), Some(password)))
}

/// url_pattern_dummy_url_canon.cc:399-410 CanonicalizeHostname.
pub fn CanonicalizeHostname(input: &str, type_: ValueType) -> Result<String, String> {
    if type_ == ValueType::kPattern {
        return Ok(input.to_owned());
    }
    CanonicalizeHostnameInternal(input, true)
}

/// url_pattern_dummy_url_canon.cc:412-424 CanonicalizePort.
pub fn CanonicalizePort(input: &str, type_: ValueType, protocol: &str) -> Result<String, String> {
    if type_ == ValueType::kPattern {
        return Ok(input.to_owned());
    }
    CanonicalizePortInternal(protocol, input)
}

/// url_pattern_dummy_url_canon.cc:426-449 CanonicalizePathname: "standard"
/// or "path" URL canonicalization by the protocol (standard when empty, as
/// the constructor's empty protocol gives the pathname pattern standard
/// canonicalization).
pub fn CanonicalizePathname(protocol: &str, input: &str, type_: ValueType) -> Result<String, String> {
    if type_ == ValueType::kPattern {
        return Ok(input.to_owned());
    }
    let standard = IsStandardProtocol(protocol).unwrap_or(true);
    CanonicalizePathnameInternal(standard, input)
}

/// url_pattern_dummy_url_canon.cc:451-465 CanonicalizeSearch: an optional
/// `?` prefix is stripped.
pub fn CanonicalizeSearch(input: &str, type_: ValueType) -> Result<String, String> {
    let stripped = MaybeStripPrefix(input, '?');
    if type_ == ValueType::kPattern {
        return Ok(stripped.to_owned());
    }
    CanonicalizeSearchInternal(stripped)
}

/// url_pattern_dummy_url_canon.cc:467-481 CanonicalizeHash: an optional `#`
/// prefix is stripped.
pub fn CanonicalizeHash(input: &str, type_: ValueType) -> Result<String, String> {
    let stripped = MaybeStripPrefix(input, '#');
    if type_ == ValueType::kPattern {
        return Ok(stripped.to_owned());
    }
    CanonicalizeHashInternal(stripped)
}

// ---- the encoding callbacks (url_pattern_dummy_url_canon.cc:483-546) ----

pub fn ProtocolEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizeProtocolInternal(input)
}

pub fn UsernameEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizeUsernameInternal(input)
}

pub fn PasswordEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizePasswordInternal(input)
}

pub fn HostnameEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizeHostnameInternal(input, false)
}

pub fn IPv6HostnameEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizeIPv6HostnameInternal(input)
}

pub fn PortEncodeCallback(input: &str) -> Result<String, String> {
    let result = CanonicalizePortInternal("", input);
    if let Ok(value) = &result {
        // A non-empty port pattern piece stays non-empty after encoding.
        debug_assert!(input.is_empty() || !value.is_empty());
    }
    result
}

pub fn StandardPathnameEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizePathnameInternal(true, input)
}

pub fn OpaquePathnameEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizePathnameInternal(false, input)
}

pub fn SearchEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizeSearchInternal(input)
}

pub fn HashEncodeCallback(input: &str) -> Result<String, String> {
    CanonicalizeHashInternal(input)
}

/// components/url_pattern/url_pattern_util.cc:252-271 TreatAsIPv6Hostname:
/// a leading `[`, possibly behind an escape or inside a grouping.
pub fn TreatAsIPv6Hostname(pattern_utf8: &str) -> bool {
    let bytes = pattern_utf8.as_bytes();
    // `[` alone cannot be an IPv6 hostname; at least `[*` is needed.
    if bytes.len() < 2 {
        return false;
    }
    if bytes[0] == b'[' {
        return true;
    }
    (bytes[0] == b'\\' || bytes[0] == b'{') && bytes[1] == b'['
}
