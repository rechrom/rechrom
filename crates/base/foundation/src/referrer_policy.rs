//! Referrer policy values shared by CSS and the network stack.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ReferrerPolicy {
    NoReferrer,
    NoReferrerWhenDowngrade,
    Origin,
    OriginWhenCrossOrigin,
    SameOrigin,
    StrictOrigin,
    #[default]
    StrictOriginWhenCrossOrigin,
    UnsafeUrl,
}

#[allow(non_snake_case)]
impl ReferrerPolicy {
    /// Modern element/meta policy keywords. Unknown values inherit the policy.
    pub fn FromString(value: &str) -> Option<Self> {
        match value
            .trim_matches(|c: char| c.is_ascii_whitespace())
            .to_ascii_lowercase()
            .as_str()
        {
            "no-referrer" => Some(Self::NoReferrer),
            "no-referrer-when-downgrade" => Some(Self::NoReferrerWhenDowngrade),
            "origin" => Some(Self::Origin),
            "origin-when-cross-origin" => Some(Self::OriginWhenCrossOrigin),
            "same-origin" => Some(Self::SameOrigin),
            "strict-origin" => Some(Self::StrictOrigin),
            "strict-origin-when-cross-origin" => Some(Self::StrictOriginWhenCrossOrigin),
            "unsafe-url" => Some(Self::UnsafeUrl),
            _ => None,
        }
    }

    /// Blink SecurityPolicy::ReferrerPolicyFromString with legacy keywords
    /// (security_policy.cc:245-295). Element attributes are not whitespace-trimmed.
    pub fn FromLegacyAttribute(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "never" | "none" => Some(Self::NoReferrer),
            "always" => Some(Self::UnsafeUrl),
            "origin-when-crossorigin" => Some(Self::OriginWhenCrossOrigin),
            "default" => Some(Self::default()),
            _ if value.trim_matches(|c: char| c.is_ascii_whitespace()) == value => {
                Self::FromString(value)
            }
            _ => None,
        }
    }
    /// A response header uses the last recognized comma-delimited policy.
    pub fn FromHeader(value: &str) -> Option<Self> {
        value.split(',').rev().find_map(Self::FromString)
    }
}

/// Read lease of the fetcher's original policy slot. Only its owning fetcher
/// exposes mutation; CSSOM and Script receive this immutable interface.
#[derive(Clone)]
pub struct ReferrerPolicyReadHandle {
    value: std::rc::Rc<std::cell::Cell<ReferrerPolicy>>,
}
#[allow(non_snake_case)]
impl ReferrerPolicyReadHandle {
    pub fn FromOwner(value: &std::rc::Rc<std::cell::Cell<ReferrerPolicy>>) -> Self {
        Self {
            value: value.clone(),
        }
    }
    pub fn Get(&self) -> ReferrerPolicy {
        self.value.get()
    }
}
