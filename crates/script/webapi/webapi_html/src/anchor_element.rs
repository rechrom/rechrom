//! HTMLAnchorElement (Blink core/html/html_anchor_element.cc) with its
//! HTMLHyperlinkElementUtils / HyperlinkElementUtils mixins (Blink
//! core/url/dom_url_utils_read_only.cc and dom_url_utils.cc over
//! HTMLAnchorElement::Url / SetURL) behind the generated
//! `HTMLAnchorElementImpl`. The [Reflect] attributes are the generated
//! defaults; the URL decomposition reads the element's completed href and
//! its setters write the href content attribute (the URL Standard's API
//! setters, `url::quirks`).

use webapi_bindings::idl::{DOMString, IDLResult};

use crate::bindings::HTMLElementBinding;
use crate::idl::{HTMLAnchorElementImpl, HTMLAreaElementImpl};

impl HTMLElementBinding<'_> {
    /// HTMLAnchorElement::Url: the href attribute completed against the
    /// document's base URL (`None` without an href attribute; `Err` with
    /// the completed string when it does not parse).
    fn HyperlinkURL(&self) -> Option<Result<url::Url, String>> {
        let href = self.Node().AttributeValueUTF16("href")?;
        let completed = self.CompleteURL(&href).ToText();
        Some(url::Url::parse(&completed).map_err(|_| completed))
    }

    /// A DOMURLUtilsReadOnly component: `read` of the parsed URL, `invalid`
    /// for a missing or unparsable href.
    fn HyperlinkPart(&self, read: fn(&url::Url) -> String, invalid: &str) -> IDLResult<DOMString> {
        Ok(DOMString::Text(match self.HyperlinkURL() {
            Some(Ok(url)) => read(&url),
            _ => invalid.into(),
        }))
    }

    /// A DOMURLUtils setter: update the parsed href with `write` and store
    /// the result in the href attribute (nothing when href does not parse).
    fn SetHyperlinkPart(&self, value: DOMString, write: fn(&mut url::Url, &str)) -> IDLResult<()> {
        let Some(Ok(mut url)) = self.HyperlinkURL() else {
            return Ok(());
        };
        write(&mut url, &value.ToText());
        self.SetAttribute("href", DOMString::Text(url.as_str().into()))
    }
}

/// The HTMLHyperlinkElementUtils / HyperlinkElementUtils members
/// (DOMURLUtilsReadOnly / DOMURLUtils over the element's href), shared by
/// HTMLAnchorElement and HTMLAreaElement (HTMLAreaElement is an
/// HTMLAnchorElement subclass in Blink, html_area_element.h, with the same
/// Url / SetURL over its href).
macro_rules! hyperlink_element_utils {
    () => {
        // DOMURLUtilsReadOnly::href: the completed URL, the attribute itself
        // when it does not parse, "" without one.
        fn href(&self) -> IDLResult<DOMString> {
            Ok(match self.HyperlinkURL() {
                Some(Ok(url)) => DOMString::Text(url.as_str().into()),
                Some(Err(raw)) => DOMString::Text(raw),
                None => DOMString::default(),
            })
        }
        fn setHref(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetAttribute("href", value)
        }
        // DOMURLUtilsReadOnly::origin: the URL's origin ("null" when opaque or
        // unparsable, "" without an href).
        fn origin(&self) -> IDLResult<DOMString> {
            Ok(DOMString::Text(match self.HyperlinkURL() {
                Some(Ok(url)) => url.origin().ascii_serialization(),
                Some(Err(_)) => "null".into(),
                None => String::new(),
            }))
        }
        fn protocol(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::protocol(url).into(), ":")
        }
        fn setProtocol(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| {
                let _ = url::quirks::set_protocol(url, value);
            })
        }
        fn username(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::username(url).into(), "")
        }
        fn setUsername(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| {
                let _ = url::quirks::set_username(url, value);
            })
        }
        fn password(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::password(url).into(), "")
        }
        fn setPassword(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| {
                let _ = url::quirks::set_password(url, value);
            })
        }
        fn host(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::host(url).into(), "")
        }
        fn setHost(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| {
                let _ = url::quirks::set_host(url, value);
            })
        }
        fn hostname(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::hostname(url).into(), "")
        }
        fn setHostname(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| {
                let _ = url::quirks::set_hostname(url, value);
            })
        }
        fn port(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::port(url).into(), "")
        }
        fn setPort(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| {
                let _ = url::quirks::set_port(url, value);
            })
        }
        fn pathname(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::pathname(url).into(), "")
        }
        fn setPathname(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| url::quirks::set_pathname(url, value))
        }
        fn search(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::search(url).into(), "")
        }
        fn setSearch(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| url::quirks::set_search(url, value))
        }
        fn hash(&self) -> IDLResult<DOMString> {
            self.HyperlinkPart(|url| url::quirks::hash(url).into(), "")
        }
        fn setHash(&mut self, value: DOMString) -> IDLResult<()> {
            self.SetHyperlinkPart(value, |url, value| url::quirks::set_hash(url, value))
        }
    };
}

#[allow(unused_variables)]
impl HTMLAnchorElementImpl for HTMLElementBinding<'_> {
    // [Reflect, ReflectOnly=(referrer policies), ReflectMissing="",
    // ReflectInvalid=""] referrerPolicy.
    fn referrerPolicy(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("referrerpolicy", REFERRER_POLICIES, Some(""), "", None)
            .unwrap_or_default())
    }
    fn setReferrerPolicy(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("referrerpolicy", value)
    }
    // [ImplementedAs=textContent] text.
    fn textContent(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Units(self.document.TextContentUTF16(self.index)))
    }
    fn setTextContent(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetTextContent(value)
    }

    hyperlink_element_utils!();
}

/// The referrer policy keywords of the ReflectOnly lists
/// (html_anchor_element.idl, html_iframe_element.idl, ...).
pub(crate) const REFERRER_POLICIES: &[&str] = &[
    "",
    "no-referrer",
    "origin",
    "no-referrer-when-downgrade",
    "origin-when-cross-origin",
    "unsafe-url",
    "same-origin",
    "strict-origin",
    "strict-origin-when-cross-origin",
];

// cpp: third_party/blink/renderer/core/html/html_area_element.cc: the
// anchor's referrerPolicy and URL decomposition over the area's href.
#[allow(unused_variables)]
impl HTMLAreaElementImpl for HTMLElementBinding<'_> {
    fn referrerPolicy(&self) -> IDLResult<DOMString> {
        Ok(self
            .ReflectEnumerated("referrerpolicy", REFERRER_POLICIES, Some(""), "", None)
            .unwrap_or_default())
    }
    fn setReferrerPolicy(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetAttribute("referrerpolicy", value)
    }
    hyperlink_element_utils!();
}
