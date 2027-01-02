//! Immutable parsed URL value shared with stylesheet consumers.
use std::{ops::Deref, rc::Rc};
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentURLValue {
    serialized: Rc<str>,
    parsed: Option<url::Url>,
}
impl DocumentURLValue {
    pub fn Empty() -> Rc<Self> {
        Rc::new(Self {
            serialized: Rc::from(""),
            parsed: None,
        })
    }
    pub fn Parsed(url: url::Url) -> Rc<Self> {
        Rc::new(Self {
            serialized: Rc::from(url.as_str()),
            parsed: Some(url),
        })
    }
    pub fn Absolute(value: &str) -> Rc<Self> {
        match url::Url::parse(value) {
            Ok(url) => Self::Parsed(url),
            Err(_) => Rc::new(Self {
                serialized: Rc::from(value),
                parsed: None,
            }),
        }
    }
    pub fn Resolve(base: &Self, value: &str) -> Rc<Self> {
        match base.CompleteURL(value) {
            Some(url) => Self::Parsed(url),
            None => Self::Absolute(value),
        }
    }
    pub fn AsStr(&self) -> &str {
        &self.serialized
    }
    pub fn IsValid(&self) -> bool {
        self.parsed.is_some()
    }
    pub fn ParsedURL(&self) -> Option<&url::Url> {
        self.parsed.as_ref()
    }
    pub fn IsEmpty(&self) -> bool {
        self.serialized.is_empty()
    }
    pub fn CompleteURL(&self, value: &str) -> Option<url::Url> {
        self.parsed.as_ref().map_or_else(
            || url::Url::parse(value).ok(),
            |base| {
                if value.is_empty() {
                    Some(base.clone())
                } else {
                    base.join(value).ok()
                }
            },
        )
    }
    pub fn IsDisallowedBaseScheme(&self) -> Option<&'static str> {
        match self.parsed.as_ref()?.scheme() {
            "data" => Some("data"),
            "javascript" => Some("javascript"),
            _ => None,
        }
    }
}
impl Deref for DocumentURLValue {
    type Target = str;
    fn deref(&self) -> &str {
        self.AsStr()
    }
}
