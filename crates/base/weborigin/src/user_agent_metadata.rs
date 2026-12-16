//! blink::UserAgentMetadata (third_party/blink/public/common/user_agent/
//! user_agent_metadata.h and user_agent_metadata.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15): the User-Agent Client Hints
//! values the embedder computes once (components/embedder_support/
//! user_agent_utils.cc GetUserAgentMetadata) and hands to the network
//! service (the Sec-CH-UA request headers, content/browser/client_hints/
//! client_hints.cc) and to every renderer (NavigatorUA::userAgentData,
//! third_party/blink/renderer/core/frame/navigator_ua.cc). A typed value:
//! the engines never ask the OS for any of it.

/// blink::UserAgentBrandVersion (user_agent_metadata.h): one brand of the
/// brand list, with its major or full version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserAgentBrandVersion {
    pub brand: String,
    pub version: String,
}

impl UserAgentBrandVersion {
    pub fn new(brand: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            brand: brand.into(),
            version: version.into(),
        }
    }
}

/// blink::UserAgentBrandList.
pub type UserAgentBrandList = Vec<UserAgentBrandVersion>;

/// blink::UserAgentBrandVersionType: whether a brand list carries the major
/// (significant) version or the full version of each brand.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UserAgentBrandVersionType {
    kMajorVersion,
    kFullVersion,
}

/// blink::UserAgentMetadata (user_agent_metadata.h). `Default` is the blank
/// metadata (every string empty, both flags false), as Blink's default
/// constructor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UserAgentMetadata {
    pub brand_version_list: UserAgentBrandList,
    pub brand_full_version_list: UserAgentBrandList,
    pub full_version: String,
    pub platform: String,
    pub platform_version: String,
    pub architecture: String,
    pub model: String,
    pub mobile: bool,
    pub bitness: String,
    pub wow64: bool,
    pub form_factors: Vec<String>,
}

impl UserAgentMetadata {
    /// UserAgentMetadata::SerializeBrandVersionList (user_agent_metadata.cc:
    /// 35-53): an RFC 8941 list of string items, each with a `v` parameter
    /// unless its version is empty; "" when an item cannot be serialized.
    pub fn SerializeBrandVersionList(list: &UserAgentBrandList) -> String {
        let mut members = Vec::with_capacity(list.len());
        for brand_version in list {
            let Some(brand) = SerializeStringItem(&brand_version.brand) else {
                return String::new();
            };
            if brand_version.version.is_empty() {
                members.push(brand);
            } else {
                let Some(version) = SerializeStringItem(&brand_version.version) else {
                    return String::new();
                };
                members.push(format!("{brand};v={version}"));
            }
        }
        members.join(", ")
    }

    /// UserAgentMetadata::SerializeBrandFullVersionList (user_agent_metadata
    /// .cc:57-59).
    pub fn SerializeBrandFullVersionList(&self) -> String {
        Self::SerializeBrandVersionList(&self.brand_full_version_list)
    }

    /// UserAgentMetadata::SerializeBrandMajorVersionList (user_agent_metadata
    /// .cc:61-63): the Sec-CH-UA header value.
    pub fn SerializeBrandMajorVersionList(&self) -> String {
        Self::SerializeBrandVersionList(&self.brand_version_list)
    }

    /// UserAgentMetadata::SerializeFormFactors (user_agent_metadata.cc:
    /// 65-72).
    pub fn SerializeFormFactors(&self) -> String {
        let mut members = Vec::with_capacity(self.form_factors.len());
        for form_factor in &self.form_factors {
            let Some(item) = SerializeStringItem(form_factor) else {
                return String::new();
            };
            members.push(item);
        }
        members.join(", ")
    }
}

/// net::structured_headers::SerializeItem of a String item (RFC 8941
/// 4.1.6, net/http/structured_headers.cc): the value quoted, with `"` and
/// `\` escaped; `None` when the value holds a character outside printable
/// ASCII (%x20-7E).
pub fn SerializeStringItem(value: &str) -> Option<String> {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for character in value.chars() {
        if !(' '..='~').contains(&character) {
            return None;
        }
        if character == '"' || character == '\\' {
            out.push('\\');
        }
        out.push(character);
    }
    out.push('"');
    Some(out)
}

/// net::structured_headers::SerializeItem of a Boolean item (RFC 8941
/// 4.1.9): `?1` or `?0` (client_hints.cc SerializeHeaderString(bool), the
/// Sec-CH-UA-Mobile and Sec-CH-UA-WoW64 values).
pub fn SerializeBooleanItem(value: bool) -> &'static str {
    if value {
        "?1"
    } else {
        "?0"
    }
}
