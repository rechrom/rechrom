//! Blink core/url_pattern (url_pattern.h / .cc at 6c1d401f): URLPattern,
//! [Exposed=(Window,Worker)].
//!
//! The pattern syntax is Chromium's third_party/liburlpattern (the
//! `liburlpattern` base root); this module is Blink's half:
//!
//! - [`URLPattern`] (url_pattern.cc): the constructors (a constructor
//!   string through liburlpattern's ConstructorStringParser, or a
//!   URLPatternInit applied over its baseURL), test() / exec() over a
//!   URLPatternInit or a URL string, the component pattern strings,
//!   hasRegExpGroups and compareComponent's comparison.
//! - [`component`] (url_pattern_component.cc): one compiled component, its
//!   encoding callback and parse options, its regular expression and group
//!   names, ShouldTreatAsStandardURL.
//! - [`canon`] (url_pattern_dummy_url_canon.cc, the default canonicalization):
//!   component canonicalization over the `url` crate's URL record.
//! - [`script_regexp`] (ScriptRegexp): the realm's RegExp with the `v` flag.
//! - [`binding`]: the generated `URLPatternImpl` over the Window's wrapper
//!   store; the worker realm binds the same natives
//!   (`workers::worker_url_pattern`).
//!
//! URLPattern.compareComponent (RuntimeEnabled=URLPatternCompareComponent)
//! and generate (RuntimeEnabled=URLPatternGenerate) are "experimental" at
//! the pinned revision, so not exposed; [`URLPattern::compareComponent`]
//! and [`component::Component::Generate`] are translated for them.

pub const AVAILABLE: bool = match option_env!("RECHROM_WEB_URL_PATTERN") {
    Some(value) => match value.as_bytes() {
        b"0" => false,
        b"1" => true,
        _ => panic!("RECHROM_WEB_URL_PATTERN must be 0 or 1"),
    },
    None => true,
};

pub use crate::idl::{URL_PATTERN_BOOTSTRAP_SOURCE, URL_PATTERN_INTERFACES};
pub const REGEXP_SOURCE: &str = include_str!("url_pattern/script_regexp.js");

pub mod binding;
pub mod canon;
pub mod component;
pub mod script_regexp;

use url::Url;

use self::canon::ValueType;
use self::component::{Component, ComponentType, URLPatternOptions};
use self::script_regexp::ScriptRegexpRunner;

/// URLPatternInit (url_pattern_init.idl): the members present in the
/// dictionary.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct URLPatternInit {
    pub protocol: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    pub hostname: Option<String>,
    pub port: Option<String>,
    pub pathname: Option<String>,
    pub search: Option<String>,
    pub hash: Option<String>,
    pub baseURL: Option<String>,
}

/// url_pattern.idl URLPatternInput: (USVString or URLPatternInit).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum URLPatternInput {
    String(String),
    Init(URLPatternInit),
}

/// url_pattern.idl URLPatternComponent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum URLPatternComponent {
    Protocol,
    Username,
    Password,
    Hostname,
    Port,
    Pathname,
    Search,
    Hash,
}

/// URLPatternComponentResult (url_pattern_component_result.idl): the
/// component's input and its groups (a group that matched nothing is
/// undefined).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct URLPatternComponentResult {
    pub input: String,
    pub groups: Vec<(String, Option<String>)>,
}

/// URLPatternResult (url_pattern_result.idl).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct URLPatternResult {
    pub inputs: Vec<URLPatternInput>,
    pub protocol: URLPatternComponentResult,
    pub username: URLPatternComponentResult,
    pub password: URLPatternComponentResult,
    pub hostname: URLPatternComponentResult,
    pub port: URLPatternComponentResult,
    pub pathname: URLPatternComponentResult,
    pub search: URLPatternComponentResult,
    pub hash: URLPatternComponentResult,
}

// url_pattern.h MatchResult: the groups of each component.
#[derive(Default)]
struct MatchResult {
    protocol: Vec<(String, Option<String>)>,
    username: Vec<(String, Option<String>)>,
    password: Vec<(String, Option<String>)>,
    hostname: Vec<(String, Option<String>)>,
    port: Vec<(String, Option<String>)>,
    pathname: Vec<(String, Option<String>)>,
    search: Vec<(String, Option<String>)>,
    hash: Vec<(String, Option<String>)>,
}

// url_pattern.h MatchInput / ApplyInit's component strings: `None` is
// Blink's null String (the default wildcard of a pattern; matched as the
// empty string).
#[derive(Clone, Debug, Default)]
struct ComponentValues {
    protocol: Option<String>,
    username: Option<String>,
    password: Option<String>,
    hostname: Option<String>,
    port: Option<String>,
    pathname: Option<String>,
    search: Option<String>,
    hash: Option<String>,
}

impl ComponentValues {
    // url_pattern.h MatchInput: each component starts as the empty string.
    fn EmptyStrings() -> Self {
        Self {
            protocol: Some(String::new()),
            username: Some(String::new()),
            password: Some(String::new()),
            hostname: Some(String::new()),
            port: Some(String::new()),
            pathname: Some(String::new()),
            search: Some(String::new()),
            hash: Some(String::new()),
        }
    }
}

// url_pattern.cc:49-73 IsAbsolutePathname: a leading slash; patterns also
// take an escaped or grouped slash ("\/foo", "{/foo}").
fn IsAbsolutePathname(pathname: &str, type_: ValueType) -> bool {
    let bytes = pathname.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    if bytes[0] == b'/' {
        return true;
    }
    if type_ == ValueType::kURL {
        return false;
    }
    if bytes.len() < 2 {
        return false;
    }
    (bytes[0] == b'\\' || bytes[0] == b'{') && bytes[1] == b'/'
}

// url_pattern.cc:77-89 IsProtocolDefaultPort.
fn IsProtocolDefaultPort(protocol: Option<&str>, port: Option<&str>) -> bool {
    let (Some(protocol), Some(port)) = (protocol, port) else {
        return false;
    };
    if protocol.is_empty() || port.is_empty() {
        return false;
    }
    // StringToInt with no parsing options: digits only.
    if !port.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let Ok(port_number) = port.parse::<i32>() else {
        return false;
    };
    canon::DefaultPortForScheme(protocol).is_some_and(|default_port| i32::from(default_port) == port_number)
}

// url_pattern.cc:94-110 EscapeBaseURLString: base URL values containing
// pattern characters must not break pattern parsing; URL values are not
// escaped.
fn EscapeBaseURLString(input: &str, type_: ValueType) -> String {
    if input.is_empty() {
        return String::new();
    }
    if type_ != ValueType::kPattern {
        return input.to_owned();
    }
    let mut result = String::with_capacity(input.len());
    liburlpattern::EscapePatternStringAndAppend(input, &mut result);
    result
}

// KURL::Port() > 0 ? String::Number(port) : "" (KURL::Port is 0 without a
// port).
fn PortString(url: &Url) -> String {
    match url.port() {
        Some(port) if port > 0 => port.to_string(),
        _ => String::new(),
    }
}

// KURL::IsHierarchical: a URL without an opaque path.
fn IsHierarchical(url: &Url) -> bool {
    !url.cannot_be_a_base()
}

// url_pattern.cc:115-257 ApplyInit: the URLPatternInit's components over
// `values` (its baseURL's first, for the components no earlier member
// sets), canonicalized for `type_`; the TypeError message on failure.
fn ApplyInit(init: &URLPatternInit, type_: ValueType, values: &mut ComponentValues) -> Result<(), String> {
    // The baseURL's components apply first; the rest of the init then
    // overrides them. Past this phase no component of a base URL stays
    // null (a wildcard).
    let mut base_url: Option<Url> = None;
    if let Some(base) = &init.baseURL {
        let parsed = match Url::parse(base) {
            Ok(url) => url,
            Err(_) => return Err(format!("Invalid baseURL '{base}'.")),
        };

        // Components are inherited from the base URL only when no
        // "earlier" component is in `init`; for a pattern, the username and
        // password are always wildcards unless given:
        //
        //                                 +-> pathname --> search --> hash
        // protocol --> hostname --> port -|
        //                                 +-> username --> password
        let has_protocol = init.protocol.is_some();
        let has_hostname = init.hostname.is_some();
        let has_port = init.port.is_some();
        let has_username = init.username.is_some();
        let has_password = init.password.is_some();
        let has_pathname = init.pathname.is_some();
        let has_search = init.search.is_some();
        let has_hash = init.hash.is_some();

        values.protocol = if has_protocol {
            None
        } else {
            Some(EscapeBaseURLString(parsed.scheme(), type_))
        };
        values.username = if type_ == ValueType::kPattern || has_protocol || has_hostname || has_port || has_username {
            None
        } else {
            Some(EscapeBaseURLString(parsed.username(), type_))
        };
        values.password = if type_ == ValueType::kPattern
            || has_protocol
            || has_hostname
            || has_port
            || has_username
            || has_password
        {
            None
        } else {
            Some(EscapeBaseURLString(parsed.password().unwrap_or(""), type_))
        };
        values.hostname = if has_protocol || has_hostname {
            None
        } else {
            Some(EscapeBaseURLString(parsed.host_str().unwrap_or(""), type_))
        };
        values.port = if has_protocol || has_hostname || has_port {
            None
        } else {
            Some(PortString(&parsed))
        };
        values.pathname = if has_protocol || has_hostname || has_port || has_pathname {
            None
        } else {
            Some(EscapeBaseURLString(parsed.path(), type_))
        };
        values.search = if has_protocol || has_hostname || has_port || has_pathname || has_search {
            None
        } else {
            Some(EscapeBaseURLString(parsed.query().unwrap_or(""), type_))
        };
        values.hash = if has_protocol || has_hostname || has_port || has_pathname || has_search || has_hash {
            None
        } else {
            Some(match parsed.fragment() {
                Some(fragment) => EscapeBaseURLString(fragment, type_),
                None => String::new(),
            })
        };
        base_url = Some(parsed);
    }

    // The init's own components over the defaults and the baseURL's.
    if let Some(protocol) = &init.protocol {
        values.protocol = Some(canon::CanonicalizeProtocol(protocol, type_)?);
    }
    if init.username.is_some() || init.password.is_some() {
        let (username, password) =
            canon::CanonicalizeUsernameAndPassword(init.username.as_deref(), init.password.as_deref(), type_)?;
        values.username = username;
        values.password = password;
    }
    if let Some(hostname) = &init.hostname {
        values.hostname = Some(canon::CanonicalizeHostname(hostname, type_)?);
    }
    if let Some(port) = &init.port {
        values.port = Some(canon::CanonicalizePort(
            port,
            type_,
            values.protocol.as_deref().unwrap_or(""),
        )?);
    }
    if let Some(init_pathname) = &init.pathname {
        let mut pathname = init_pathname.clone();
        if let Some(base_url) = &base_url {
            if IsHierarchical(base_url) && !IsAbsolutePathname(&pathname, type_) {
                // Resolve the relative pathname against the baseURL path up
                // to and including its last slash; without one it stays as
                // given.
                let base_path = EscapeBaseURLString(base_url.path(), type_);
                if let Some(slash_index) = base_path.rfind('/') {
                    pathname = format!("{}{}", &base_path[..=slash_index], pathname);
                }
            }
        }
        values.pathname = Some(canon::CanonicalizePathname(
            values.protocol.as_deref().unwrap_or(""),
            &pathname,
            type_,
        )?);
    }
    if let Some(search) = &init.search {
        values.search = Some(canon::CanonicalizeSearch(search, type_)?);
    }
    if let Some(hash) = &init.hash {
        values.hash = Some(canon::CanonicalizeHash(hash, type_)?);
    }
    Ok(())
}

// url_pattern.cc:288-316 MakeURLPatternInit.
fn MakeURLPatternInit(result: &liburlpattern::ConstructorStringParserResult<'_>) -> URLPatternInit {
    URLPatternInit {
        protocol: result.protocol.map(str::to_owned),
        username: result.username.map(str::to_owned),
        password: result.password.map(str::to_owned),
        hostname: result.hostname.map(str::to_owned),
        port: result.port.map(str::to_owned),
        pathname: result.pathname.map(str::to_owned),
        search: result.search.map(str::to_owned),
        hash: result.hash.map(str::to_owned),
        baseURL: None,
    }
}

// url_pattern.cc:860-885 URLToMatchInput.
fn URLToMatchInput(url: &Url, input: &mut ComponentValues) {
    input.protocol = Some(url.scheme().to_owned());
    if !url.username().is_empty() {
        input.username = Some(url.username().to_owned());
    }
    if let Some(password) = url.password().filter(|password| !password.is_empty()) {
        input.password = Some(password.to_owned());
    }
    if let Some(host) = url.host_str().filter(|host| !host.is_empty()) {
        input.hostname = Some(host.to_owned());
    }
    if let Some(port) = url.port().filter(|&port| port > 0) {
        input.port = Some(port.to_string());
    }
    if !url.path().is_empty() {
        input.pathname = Some(url.path().to_owned());
    }
    if let Some(query) = url.query().filter(|query| !query.is_empty()) {
        input.search = Some(query.to_owned());
    }
    if let Some(fragment) = url.fragment() {
        input.hash = Some(fragment.to_owned());
    }
}

// The TypeError of a URLPatternInit given with a second baseURL argument
// (url_pattern.cc:379-382, 777-780).
fn InitWithBaseURLError(base_url: &str) -> String {
    format!(
        "Invalid second argument baseURL '{base_url}' provided with a URLPatternInit input. Use the URLPatternInit.baseURL property instead."
    )
}

/// url_pattern.h:32-179 URLPattern.
#[derive(Debug)]
pub struct URLPattern {
    protocol_: Component,
    username_: Component,
    password_: Component,
    hostname_: Component,
    port_: Component,
    pathname_: Component,
    search_: Component,
    hash_: Component,
    options_: URLPatternOptions,
}

impl URLPattern {
    /// url_pattern.cc:372-431 Create(input, base_url, options): the
    /// constructor `new URLPattern(input, baseURL, options)`, and a
    /// constructor string without a base URL (`base_url` None).
    pub fn CreateWithBaseURL(
        input: &URLPatternInput,
        base_url: Option<&str>,
        options: &URLPatternOptions,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> Result<URLPattern, String> {
        let input_string = match input {
            URLPatternInput::Init(_) => return Err(InitWithBaseURLError(base_url.unwrap_or(""))),
            URLPatternInput::String(input_string) => input_string,
        };

        let mut constructor_string_parser = liburlpattern::ConstructorStringParser::new(input_string);

        let mut protocol_component: Option<Component> = None;
        let mut exception: Option<String> = None;
        let status = constructor_string_parser.Parse(&mut |protocol_string: &str| {
            match Component::Compile(Some(protocol_string), ComponentType::kProtocol, None, options, regexp) {
                Ok(component) => {
                    let standard = component.ShouldTreatAsStandardURL(regexp);
                    protocol_component = Some(component);
                    Ok(standard)
                }
                Err(message) => {
                    exception = Some(message);
                    Err("Failed to compile protocol".into())
                }
            }
        });

        if let Some(message) = exception {
            return Err(message);
        }
        if status.is_err() {
            return Err(format!(
                "Invalid input string '{input_string}'. It unexpectedly fails to tokenize."
            ));
        }
        let mut init = MakeURLPatternInit(constructor_string_parser.GetResult());

        if base_url.is_none() && init.protocol.is_none() {
            return Err(format!(
                "Relative constructor string '{input_string}' must have a base URL passed as the second argument."
            ));
        }

        if let Some(base_url) = base_url {
            init.baseURL = Some(base_url.to_owned());
        }

        Self::CreateFromInit(&init, protocol_component, options, regexp)
    }

    /// url_pattern.cc:441-452 Create(input, options): `new
    /// URLPattern(input, options)`.
    pub fn Create(
        input: &URLPatternInput,
        options: &URLPatternOptions,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> Result<URLPattern, String> {
        match input {
            URLPatternInput::Init(init) => Self::CreateFromInit(init, None, options, regexp),
            URLPatternInput::String(_) => Self::CreateWithBaseURL(input, None, options, regexp),
        }
    }

    /// url_pattern.cc:467-557 Create(init, precomputed_protocol_component,
    /// options): each component defaults to a wildcard (null), the init is
    /// applied over it, and each pattern is compiled.
    pub fn CreateFromInit(
        init: &URLPatternInit,
        precomputed_protocol_component: Option<Component>,
        options: &URLPatternOptions,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> Result<URLPattern, String> {
        let mut values = ComponentValues::default();
        ApplyInit(init, ValueType::kPattern, &mut values)?;

        // A port pattern that is exactly the protocol's default port is
        // canonicalized here, on the whole value (the encoding callbacks see
        // pieces).
        if IsProtocolDefaultPort(values.protocol.as_deref(), values.port.as_deref()) {
            values.port = Some(String::new());
        }

        let protocol_ = match precomputed_protocol_component {
            Some(component) => component,
            None => Component::Compile(values.protocol.as_deref(), ComponentType::kProtocol, None, options, regexp)?,
        };
        let protocol = Some(&protocol_);
        let username_ =
            Component::Compile(values.username.as_deref(), ComponentType::kUsername, protocol, options, regexp)?;
        let password_ =
            Component::Compile(values.password.as_deref(), ComponentType::kPassword, protocol, options, regexp)?;
        let hostname_ =
            Component::Compile(values.hostname.as_deref(), ComponentType::kHostname, protocol, options, regexp)?;
        let port_ = Component::Compile(values.port.as_deref(), ComponentType::kPort, protocol, options, regexp)?;
        let pathname_ =
            Component::Compile(values.pathname.as_deref(), ComponentType::kPathname, protocol, options, regexp)?;
        let search_ =
            Component::Compile(values.search.as_deref(), ComponentType::kSearch, protocol, options, regexp)?;
        let hash_ = Component::Compile(values.hash.as_deref(), ComponentType::kHash, protocol, options, regexp)?;

        Ok(URLPattern {
            protocol_,
            username_,
            password_,
            hostname_,
            port_,
            pathname_,
            search_,
            hash_,
            options_: *options,
        })
    }

    /// url_pattern.cc:579-590 test.
    pub fn test(
        &self,
        input: &URLPatternInput,
        base_url: Option<&str>,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> Result<bool, String> {
        Ok(self.Match(input, base_url, false, regexp)?.0)
    }

    /// url_pattern.cc:592-607 exec: the URLPatternResult, or `None` (null)
    /// without a match.
    pub fn exec(
        &self,
        input: &URLPatternInput,
        base_url: Option<&str>,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> Result<Option<URLPatternResult>, String> {
        Ok(self.Match(input, base_url, true, regexp)?.1)
    }

    /// url_pattern.cc:626-656: the component pattern strings.
    pub fn protocol(&self) -> String {
        self.protocol_.GeneratePatternString()
    }
    pub fn username(&self) -> String {
        self.username_.GeneratePatternString()
    }
    pub fn password(&self) -> String {
        self.password_.GeneratePatternString()
    }
    pub fn hostname(&self) -> String {
        self.hostname_.GeneratePatternString()
    }
    pub fn port(&self) -> String {
        self.port_.GeneratePatternString()
    }
    pub fn pathname(&self) -> String {
        self.pathname_.GeneratePatternString()
    }
    pub fn search(&self) -> String {
        self.search_.GeneratePatternString()
    }
    pub fn hash(&self) -> String {
        self.hash_.GeneratePatternString()
    }

    /// url_pattern.cc:658-664 hasRegExpGroups.
    pub fn hasRegExpGroups(&self) -> bool {
        [
            &self.protocol_,
            &self.username_,
            &self.password_,
            &self.hostname_,
            &self.port_,
            &self.pathname_,
            &self.search_,
            &self.hash_,
        ]
        .iter()
        .any(|component| component.HasRegExpGroups())
    }

    /// url_pattern.cc:667-694 compareComponent (RuntimeEnabled
    /// URLPatternCompareComponent, experimental: not bound).
    pub fn compareComponent(component: URLPatternComponent, left: &URLPattern, right: &URLPattern) -> i32 {
        match component {
            URLPatternComponent::Protocol => Component::Compare(&left.protocol_, &right.protocol_),
            URLPatternComponent::Username => Component::Compare(&left.username_, &right.username_),
            URLPatternComponent::Password => Component::Compare(&left.password_, &right.password_),
            URLPatternComponent::Hostname => Component::Compare(&left.hostname_, &right.hostname_),
            URLPatternComponent::Port => Component::Compare(&left.port_, &right.port_),
            URLPatternComponent::Pathname => Component::Compare(&left.pathname_, &right.pathname_),
            URLPatternComponent::Search => Component::Compare(&left.search_, &right.search_),
            URLPatternComponent::Hash => Component::Compare(&left.hash_, &right.hash_),
        }
    }

    /// URLPatternOptions.ignoreCase of this pattern.
    pub fn IgnoreCase(&self) -> bool {
        self.options_.ignore_case
    }

    // url_pattern.cc:763-858 Match(input, base_url, result): whether the
    // input matches, and the URLPatternResult when `want_result`. A
    // URLPatternInit with a second baseURL argument throws; inputs that do
    // not parse simply do not match.
    fn Match(
        &self,
        input: &URLPatternInput,
        base_url: Option<&str>,
        want_result: bool,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> Result<(bool, Option<URLPatternResult>), String> {
        // Each URL component value starts as the empty string; the input is
        // layered on top.
        let mut match_input = ComponentValues::EmptyStrings();
        let mut inputs = Vec::new();

        match input {
            URLPatternInput::Init(init) => {
                if let Some(base_url) = base_url {
                    return Err(InitWithBaseURLError(base_url));
                }
                inputs.push(input.clone());
                // An exception applying the init is a failure to match.
                if ApplyInit(init, ValueType::kURL, &mut match_input).is_err() {
                    return Ok((false, None));
                }
            }
            URLPatternInput::String(input_string) => {
                let parsed_base_url = match base_url {
                    Some(base_url) => match Url::parse(base_url) {
                        Ok(url) => Some(url),
                        // A failure to match, not an exception.
                        Err(_) => return Ok((false, None)),
                    },
                    None => None,
                };

                inputs.push(input.clone());
                if let Some(base_url) = base_url {
                    inputs.push(URLPatternInput::String(base_url.to_owned()));
                }

                // The input string as a fully resolved URL.
                let url = match Url::options().base_url(parsed_base_url.as_ref()).parse(input_string) {
                    Ok(url) => url,
                    Err(_) => return Ok((false, None)),
                };
                URLToMatchInput(&url, &mut match_input);
            }
        }

        if !want_result {
            return Ok((self.MatchInput(&match_input, None, regexp), None));
        }

        let mut match_result = MatchResult::default();
        if !self.MatchInput(&match_input, Some(&mut match_result), regexp) {
            return Ok((false, None));
        }

        let component = |input: &Option<String>, groups: Vec<(String, Option<String>)>| URLPatternComponentResult {
            input: input.clone().unwrap_or_default(),
            groups,
        };
        Ok((
            true,
            Some(URLPatternResult {
                inputs,
                protocol: component(&match_input.protocol, match_result.protocol),
                username: component(&match_input.username, match_result.username),
                password: component(&match_input.password, match_result.password),
                hostname: component(&match_input.hostname, match_result.hostname),
                port: component(&match_input.port, match_result.port),
                pathname: component(&match_input.pathname, match_result.pathname),
                search: component(&match_input.search, match_result.search),
                hash: component(&match_input.hash, match_result.hash),
            }),
        ))
    }

    // url_pattern.cc:887-916 Match(input, result): every component must
    // match its input.
    fn MatchInput(
        &self,
        input: &ComponentValues,
        result: Option<&mut MatchResult>,
        regexp: &mut ScriptRegexpRunner<'_, '_>,
    ) -> bool {
        let text = |value: &Option<String>| value.clone().unwrap_or_default();
        match result {
            None => {
                self.protocol_.Match(&text(&input.protocol), None, regexp)
                    && self.username_.Match(&text(&input.username), None, regexp)
                    && self.password_.Match(&text(&input.password), None, regexp)
                    && self.hostname_.Match(&text(&input.hostname), None, regexp)
                    && self.port_.Match(&text(&input.port), None, regexp)
                    && self.pathname_.Match(&text(&input.pathname), None, regexp)
                    && self.search_.Match(&text(&input.search), None, regexp)
                    && self.hash_.Match(&text(&input.hash), None, regexp)
            }
            Some(result) => {
                self.protocol_.Match(&text(&input.protocol), Some(&mut result.protocol), regexp)
                    && self.username_.Match(&text(&input.username), Some(&mut result.username), regexp)
                    && self.password_.Match(&text(&input.password), Some(&mut result.password), regexp)
                    && self.hostname_.Match(&text(&input.hostname), Some(&mut result.hostname), regexp)
                    && self.port_.Match(&text(&input.port), Some(&mut result.port), regexp)
                    && self.pathname_.Match(&text(&input.pathname), Some(&mut result.pathname), regexp)
                    && self.search_.Match(&text(&input.search), Some(&mut result.search), regexp)
                    && self.hash_.Match(&text(&input.hash), Some(&mut result.hash), regexp)
            }
        }
    }
}
