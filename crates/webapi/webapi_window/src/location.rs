//! Location and History URL state of one Window (Blink core/frame/location.cc,
//! core/frame/history.cc at 6c1d401f). Moved from
//! crates/webapi/webapi/src/window_bindings.rs. The facade's Window bindings
//! dispatch `location.*`, `document.URL` and History's URL update here;
//! navigation leaves through the `LocationNavigator` door.

use crate::doors::{LocationNavigation, LocationNavigator};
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

    /// History::pushState / replaceState URL update: resolve `input` against
    /// `base` (default: the current URL), require the same origin, then make
    /// it the document URL.
    pub fn UpdateHistoryURL(&mut self, input: &str, base: Option<&str>) -> HostResult {
        let base = base.unwrap_or(&self.attributes["href"]);
        let mut url = URLRecord::new();
        url.set(base);
        if !url.set(input) {
            return error("Invalid URL");
        }
        let href = url.part(URL);
        if url.origin() != self.attributes["origin"] {
            return error("History URL must have the same origin");
        }
        self.SetURL(href);
        HostResult::default()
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
                navigator(LocationNavigation {
                    url: url.into(),
                    referrer,
                    replace_history,
                });
            }
            HostResult::default()
        })
    }
}

impl Default for Location {
    fn default() -> Self {
        Self::new()
    }
}
