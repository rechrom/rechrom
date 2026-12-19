//! Location and History URL state of one Window (Blink core/frame/location.cc,
//! core/frame/history.cc at 6c1d401f). Moved from
//! crates/script/webapi/webapi/src/window_bindings.rs. The facade's Window bindings
//! dispatch `location.*`, `document.URL` and History's URL update here;
//! navigation leaves through the `LocationNavigator` door.

use crate::doors::{LocationNavigation, LocationNavigator};
use crate::idl::LocationImpl;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};
use javascript::javascript_runtime::{
    HostContinuation, HostResult, HostValue, JavaScriptExceptionKind,
};
use std::collections::HashMap;
use webapi_bindings::host_result::type_error as error;
use webapi_bindings::url_record::*;

/// The current document URL decomposed into Location's attributes.
pub struct Location {
    attributes: HashMap<String, String>,
    document_domain: String,
}

impl Location {
    /// A Location for `about:blank`.
    pub fn new() -> Self {
        let mut location = Self {
            attributes: HashMap::new(),
            document_domain: String::new(),
        };
        location.SetURL("about:blank".into());
        location
    }

    // cpp: webapi/window_bindings.cc:66-96
    pub fn SetURL(&mut self, input: String) {
        self.attributes = HashMap::from([
            ("host".into(), String::new()),
            ("hostname".into(), String::new()),
            ("port".into(), String::new()),
        ]);
        self.attributes.insert("href".into(), input.clone());
        let colon = input.find(':');
        let protocol = colon.map_or_else(String::new, |n| input[..n + 1].to_owned());
        self.attributes.insert("protocol".into(), protocol.clone());
        self.attributes.insert("origin".into(), "null".into());
        let mut url = URLRecord::new();
        if url.set(&input) {
            let hostname = url.part(HOST);
            let mut port = url.part(PORT);
            if (protocol == "https:" && port == "443") || (protocol == "http:" && port == "80") {
                port.clear();
            }
            self.document_domain = hostname.clone();
            self.attributes.insert("hostname".into(), hostname.clone());
            self.attributes.insert("port".into(), port.clone());
            let authority = hostname
                + &if port.is_empty() {
                    String::new()
                } else {
                    format!(":{port}")
                };
            self.attributes.insert("host".into(), authority.clone());
            self.attributes.insert("pathname".into(), url.part(PATH));
            if protocol == "https:" || protocol == "http:" {
                self.attributes
                    .insert("origin".into(), protocol + "//" + &authority);
            }
        } else {
            let begin = colon.map_or(0, |n| n + 1);
            let end = input[begin..]
                .find(['?', '#'])
                .map_or(input.len(), |n| begin + n);
            self.attributes
                .insert("pathname".into(), input[begin..end].into());
        }
        let hash = input.find('#');
        let query = input.find('?');
        self.attributes.insert(
            "hash".into(),
            hash.filter(|&n| n + 1 < input.len())
                .map_or_else(String::new, |n| input[n..].into()),
        );
        self.attributes.insert(
            "search".into(),
            query
                .filter(|&n| n < hash.unwrap_or(usize::MAX) && n + 1 < input.len())
                .map_or_else(String::new, |n| {
                    input[n..hash.unwrap_or(input.len())].into()
                }),
        );
    }

    /// A Location attribute (`href`, `origin`, `pathname`, ...).
    pub fn Attribute(&self, name: &str) -> Option<&String> {
        self.attributes.get(name)
    }
    pub fn Href(&self) -> &str {
        &self.attributes["href"]
    }
    pub fn Origin(&self) -> &str {
        &self.attributes["origin"]
    }
    pub fn Hostname(&self) -> &str {
        &self.attributes["hostname"]
    }
    /// The host of the last parseable URL (retained across unparseable ones).
    pub fn DocumentDomain(&self) -> &str {
        &self.document_domain
    }

    /// Location::SetLocation for `assign`, `replace` and the `href` setter.
    /// Blink completes the URL against the entered document, then requests
    /// kStandard or kReplaceCurrentItem navigation. Do not mutate current
    /// Location while the outgoing document still runs. Coercion may execute
    /// user JS, so the returned continuation runs outside Window's borrow.
    pub fn SetLocationContinuation(
        &self,
        argument: Option<HostValue>,
        missing: bool,
        replace_history: bool,
        navigator: Option<LocationNavigator>,
    ) -> HostContinuation {
        let argument = argument.unwrap_or_default();
        let referrer = self.attributes["href"].clone();
        Box::new(move |runtime| {
            if missing {
                return error("Location method requires a URL");
            }
            let converted = runtime.ToString(&argument);
            if converted.exception.is_some() || converted.thrown.is_some() {
                return converted;
            }
            let text = match converted.value {
                HostValue::String(text) => text,
                // Location.href is USVString: this is its declared IDL
                // replacement of unpaired surrogates, after VM ToString.
                HostValue::String16(units) => String::from_utf16_lossy(&units),
                _ => unreachable!(),
            };
            let resolved = url::Url::parse(&referrer)
                .ok()
                .and_then(|base| base.join(&text).ok());
            let Some(url) = resolved else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kSyntaxError,
                    "Invalid navigation URL",
                );
            };
            if let Some(navigator) = navigator {
                navigator(
                    LocationNavigation {
                        url: url.into(),
                        referrer,
                        replace_history,
                        reload: false,
                    },
                    Some(runtime),
                );
            }
            HostResult::default()
        })
    }
}

/// Location (location.idl) behind the generated `LocationImpl`: attribute
/// reads of the Window's Location, and Location::SetLocation for `assign`,
/// `replace` and the attribute setters (location.cc:157-345). The FrameLoader
/// request is left in `navigation`; the facade hands it to the
/// `LocationNavigator` door once its Window borrow is released.
pub struct LocationBinding<'a> {
    pub location: &'a Location,
    pub navigation: Option<LocationNavigation>,
}

impl LocationBinding<'_> {
    fn Read(&self, name: &str) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            self.location.Attribute(name).cloned().unwrap_or_default(),
        ))
    }

    /// The document URL as a parsed URL (KURL of GetDocument()->Url()).
    fn DocumentURL(&self) -> Option<url::Url> {
        url::Url::parse(self.location.Href()).ok()
    }

    /// Location::SetLocation (location.cc:274-345): complete `input`
    /// against the entered document, throw SyntaxError for an invalid URL,
    /// then request a kStandard or kReplaceCurrentItem navigation.
    fn SetLocation(&mut self, input: &str, replace_history: bool) -> IDLResult<()> {
        let referrer = self.location.Href().to_owned();
        let completed = url::Url::parse(&referrer)
            .ok()
            .and_then(|base| base.join(input).ok())
            .or_else(|| url::Url::parse(input).ok());
        let Some(url) = completed else {
            return Err(IDLException::DOM(
                "SyntaxError",
                format!("'{input}' is not a valid URL."),
            ));
        };
        self.navigation = Some(LocationNavigation {
            url: url.into(),
            referrer,
            replace_history,
            reload: false,
        });
        Ok(())
    }

    /// The setters that edit one component of the document URL, then
    /// SetLocation (location.cc:165-242).
    fn SetComponent(&mut self, edit: impl FnOnce(&mut url::Url) -> IDLResult<()>) -> IDLResult<()> {
        let Some(mut url) = self.DocumentURL() else {
            return Ok(());
        };
        edit(&mut url)?;
        self.SetLocation(url.as_str(), false)
    }
}

impl LocationImpl for LocationBinding<'_> {
    fn assign(&mut self, url: DOMString) -> IDLResult<()> {
        self.SetLocation(&url.ToText(), false)
    }
    fn replace(&mut self, url: DOMString) -> IDLResult<()> {
        self.SetLocation(&url.ToText(), true)
    }
    // Location::reload (location.cc:262-272): a javascript: Document URL
    // reloads nothing; otherwise the Window's own frame runs
    // LocalFrame::Reload(WebFrameLoadType::kReload). The !IsAttached()
    // early return is the Page's: a Window whose Document is no longer its
    // frame's active one navigates nothing (script_runner WindowEffects).
    fn reload(&mut self) -> IDLResult<()> {
        let href = self.location.Href();
        // KURL::ProtocolIsJavaScript: the scheme, ASCII case-insensitively.
        if href
            .split_once(':')
            .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("javascript"))
        {
            return Ok(());
        }
        self.navigation = Some(LocationNavigation {
            url: href.to_owned(),
            referrer: href.to_owned(),
            replace_history: false,
            reload: true,
        });
        Ok(())
    }
    fn href(&self) -> IDLResult<DOMString> {
        self.Read("href")
    }
    fn setHref(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetLocation(&value.ToText(), false)
    }
    fn toString(&mut self) -> IDLResult<DOMString> {
        self.Read("href")
    }
    fn origin(&self) -> IDLResult<DOMString> {
        self.Read("origin")
    }
    fn protocol(&self) -> IDLResult<DOMString> {
        self.Read("protocol")
    }
    fn setProtocol(&mut self, value: DOMString) -> IDLResult<()> {
        let protocol = value.ToText();
        self.SetComponent(|url| {
            let scheme = protocol.split(':').next().unwrap_or_default();
            url.set_scheme(scheme).map_err(|()| {
                IDLException::DOM("SyntaxError", format!("'{protocol}' is an invalid protocol."))
            })
        })
    }
    fn host(&self) -> IDLResult<DOMString> {
        self.Read("host")
    }
    // KURL::SetHostAndPort: the host, then the port after its last ':'.
    fn setHost(&mut self, value: DOMString) -> IDLResult<()> {
        let value = value.ToText();
        self.SetComponent(|url| {
            // An IPv6 literal keeps its colons inside the brackets.
            let split = match value.find(']') {
                Some(end) if value.starts_with('[') => value[end..].find(':').map(|n| end + n),
                _ => value.find(':'),
            };
            let (host, port) = match split {
                Some(at) => (&value[..at], Some(&value[at + 1..])),
                None => (value.as_str(), None),
            };
            if url.set_host(Some(host)).is_ok() {
                if let Some(port) = port.and_then(|port| port.parse::<u16>().ok()) {
                    let _ = url.set_port(Some(port));
                }
            }
            Ok(())
        })
    }
    fn hostname(&self) -> IDLResult<DOMString> {
        self.Read("hostname")
    }
    fn setHostname(&mut self, value: DOMString) -> IDLResult<()> {
        let value = value.ToText();
        self.SetComponent(|url| {
            let _ = url.set_host(Some(&value));
            Ok(())
        })
    }
    fn port(&self) -> IDLResult<DOMString> {
        self.Read("port")
    }
    // KURL::SetPort: the leading digits; an empty port clears it.
    fn setPort(&mut self, value: DOMString) -> IDLResult<()> {
        let value = value.ToText();
        self.SetComponent(|url| {
            let digits: String = value.chars().take_while(char::is_ascii_digit).collect();
            let port = if value.is_empty() {
                Some(None)
            } else {
                digits.parse::<u16>().ok().map(Some)
            };
            if let Some(port) = port {
                let _ = url.set_port(port);
            }
            Ok(())
        })
    }
    fn pathname(&self) -> IDLResult<DOMString> {
        self.Read("pathname")
    }
    fn setPathname(&mut self, value: DOMString) -> IDLResult<()> {
        let value = value.ToText();
        self.SetComponent(|url| {
            url.set_path(&value);
            Ok(())
        })
    }
    fn search(&self) -> IDLResult<DOMString> {
        self.Read("search")
    }
    // KURL::SetQuery: a leading '?' is not part of the query.
    fn setSearch(&mut self, value: DOMString) -> IDLResult<()> {
        let value = value.ToText();
        self.SetComponent(|url| {
            let query = value.strip_prefix('?').unwrap_or(&value);
            url.set_query((!query.is_empty()).then_some(query));
            Ok(())
        })
    }
    fn hash(&self) -> IDLResult<DOMString> {
        self.Read("hash")
    }
    // Location::setHash: no navigation when the canonical fragment does
    // not change (location.cc:225-242).
    fn setHash(&mut self, value: DOMString) -> IDLResult<()> {
        let value = value.ToText();
        let Some(mut url) = self.DocumentURL() else {
            return Ok(());
        };
        let old = url.fragment().map(str::to_owned);
        url.set_fragment(Some(value.strip_prefix('#').unwrap_or(&value)));
        if old.as_deref().unwrap_or_default() == url.fragment().unwrap_or_default() {
            return Ok(());
        }
        self.SetLocation(url.as_str(), false)
    }
}

impl Default for Location {
    fn default() -> Self {
        Self::new()
    }
}
