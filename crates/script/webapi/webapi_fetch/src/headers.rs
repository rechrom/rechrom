//! Headers behind its generated `HeadersImpl` (idl/headers.idl).
//! Chromium core/fetch/headers.cc and fetch_header_list.cc: the header
//! list, its validation, combination and the sort-and-combine iteration.
//! Guards follow the owner (headers.cc:75-140,153-205,238-300).

use crate::idl::HeadersImpl;
use crate::wrapper_store::FetchBindingsHost;
#[allow(unused_imports)]
use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use loader::network::cors;
use std::any::Any;
use std::cell::RefCell;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// FetchHeaderList (fetch_header_list.cc): the header list in insertion
/// order. Names keep the case they were appended with and match
/// byte-case-insensitively.
#[derive(Default)]
pub struct FetchHeaderList {
    list: Vec<(String, String)>,
}

impl FetchHeaderList {
    /// FetchHeaderList::IsValidHeaderName: a field-name token
    /// (net::HttpUtil::IsValidHeaderName).
    pub fn IsValidHeaderName(name: &str) -> bool {
        !name.is_empty()
            && name.bytes().all(|byte| {
                byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
            })
    }
    /// FetchHeaderList::IsValidHeaderValue: no NUL, CR or LF
    /// (net::HttpUtil::IsValidHeaderValue).
    pub fn IsValidHeaderValue(value: &str) -> bool {
        !value.contains(['\0', '\r', '\n'])
    }
    /// FetchUtils::NormalizeHeaderValue: strip leading and trailing HTTP
    /// whitespace (tab, LF, CR, space).
    pub fn NormalizeHeaderValue(value: &str) -> &str {
        value.trim_matches(['\t', '\n', '\r', ' '])
    }
    fn Matches(a: &str, b: &str) -> bool {
        a.eq_ignore_ascii_case(b)
    }
    pub fn Append(&mut self, name: &str, value: &str) {
        self.list.push((name.to_owned(), value.to_owned()));
    }
    /// The header list in insertion order.
    pub fn List(&self) -> &[(String, String)] {
        &self.list
    }
    /// FetchHeaderList::ExtractMIMEType (fetch_header_list.cc:59-69): the
    /// combined Content-Type value, ASCII lowercase, or the empty string.
    pub fn ExtractMIMEType(&self) -> String {
        self.Get("content-type")
            .map(|value| value.to_ascii_lowercase())
            .unwrap_or_default()
    }
    /// FetchHeaderList::Set: the first match takes the value, the others
    /// are removed; no match appends.
    pub fn Set(&mut self, name: &str, value: &str) {
        match self.list.iter().position(|(n, _)| Self::Matches(n, name)) {
            Some(first) => {
                self.list[first].1 = value.to_owned();
                let mut index = 0;
                self.list.retain(|(n, _)| {
                    let keep = index <= first || !Self::Matches(n, name);
                    index += 1;
                    keep
                });
            }
            None => self.Append(name, value),
        }
    }
    pub fn Remove(&mut self, name: &str) {
        self.list.retain(|(n, _)| !Self::Matches(n, name));
    }
    pub fn Has(&self, name: &str) -> bool {
        self.list.iter().any(|(n, _)| Self::Matches(n, name))
    }
    /// FetchHeaderList::Get: the matching values joined by ", ".
    pub fn Get(&self, name: &str) -> Option<String> {
        let mut values = self
            .list
            .iter()
            .filter(|(n, _)| Self::Matches(n, name))
            .map(|(_, value)| value.as_str())
            .peekable();
        values.peek()?;
        Some(values.collect::<Vec<_>>().join(", "))
    }
    /// FetchHeaderList::GetSetCookie.
    pub fn GetSetCookie(&self) -> Vec<String> {
        self.list
            .iter()
            .filter(|(n, _)| Self::Matches(n, "set-cookie"))
            .map(|(_, value)| value.clone())
            .collect()
    }
    /// FetchHeaderList::SortAndCombine (fetch_header_list.cc:150-186): the
    /// lowercase names in byte order, each with its combined value, except
    /// `set-cookie`, whose values stay separate.
    pub fn SortAndCombine(&self) -> Vec<(String, String)> {
        let mut names: Vec<String> = self
            .list
            .iter()
            .map(|(name, _)| name.to_ascii_lowercase())
            .collect();
        names.sort();
        names.dedup();
        let mut combined = Vec::new();
        for name in names {
            if name == "set-cookie" {
                for value in self.GetSetCookie() {
                    combined.push((name.clone(), value));
                }
            } else if let Some(value) = self.Get(&name) {
                combined.push((name, value));
            }
        }
        combined
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) enum Guard {
    #[default]
    None,
    Request,
    NoCors,
    Response,
    Immutable,
}

impl Guard {
    fn Allows(self, name: &str, value: &str) -> IDLResult<bool> {
        Ok(match self {
            Self::None => true,
            Self::Request => !cors::IsForbiddenRequestHeader(name, value),
            Self::NoCors => cors::IsNoCorsSafelistedHeader(name, value),
            Self::Response => !cors::IsForbiddenResponseHeaderName(name),
            Self::Immutable => return Err(Invalid("Headers are immutable")),
        })
    }
}

pub struct Headers {
    guard: Guard,
    pub header_list: RefCell<FetchHeaderList>,
}

impl Headers {
    pub fn Create() -> std::rc::Rc<Self> {
        Self::Guarded(Guard::None)
    }

    pub(crate) fn Guarded(guard: Guard) -> std::rc::Rc<Self> {
        std::rc::Rc::new(Self {
            guard,
            header_list: Default::default(),
        })
    }

    pub(crate) fn ForRequest(no_cors: bool) -> std::rc::Rc<Self> {
        Self::Guarded(if no_cors {
            Guard::NoCors
        } else {
            Guard::Request
        })
    }

    pub(crate) fn CreateWithList(guard: Guard, list: &FetchHeaderList) -> std::rc::Rc<Self> {
        std::rc::Rc::new(Self {
            guard,
            header_list: RefCell::new(FetchHeaderList {
                list: list.list.clone(),
            }),
        })
    }

    pub(crate) fn CloneHeaders(&self) -> std::rc::Rc<Self> {
        Self::CreateWithList(self.guard, &self.header_list.borrow())
    }

    /// Headers::FillWith (headers.cc:333-370): the converted HeadersInit,
    /// a sequence of name/value pairs or a record.
    pub fn FillWith(&self, init: Option<HostValue>) -> IDLResult<()> {
        match init {
            Some(HostValue::Array(pairs)) => {
                for pair in pairs {
                    let HostValue::Array(pair) = pair else {
                        return Err(Invalid("Invalid value"));
                    };
                    let [name, value] = pair.as_slice() else {
                        return Err(Invalid("Invalid value"));
                    };
                    HeadersBinding::AppendTo(self, &ByteString(name)?, &ByteString(value)?)?;
                }
            }
            Some(HostValue::Record(entries)) => {
                for (name, value) in entries {
                    HeadersBinding::AppendTo(self, &name, &ByteString(&value)?)?;
                }
            }
            Some(HostValue::Undefined(_)) | None => {}
            Some(_) => return Err(Invalid("Invalid value")),
        }
        Ok(())
    }
    /// Headers::append (headers.cc:75-140).
    pub fn Append(&self, name: &str, value: &str) -> IDLResult<()> {
        HeadersBinding::AppendTo(self, name, value)
    }
}

impl ScriptNativeObject for Headers {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        self as *const Self as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "Headers"
    }
}

fn Invalid(what: &str) -> IDLException {
    IDLException::TypeError(what.into())
}

/// A ByteString of the HeadersInit conversion (Web IDL 3.2.11: no code
/// unit above U+00FF).
fn ByteString(value: &HostValue) -> IDLResult<String> {
    let text = match value {
        HostValue::String(text) => text.clone(),
        HostValue::String16(units) => String::from_utf16_lossy(units),
        _ => return Err(Invalid("Invalid value")),
    };
    if text.chars().any(|c| c as u32 > 0xFF) {
        return Err(IDLException::TypeError(
            "Failed to construct 'Headers': Value is not a valid ByteString.".into(),
        ));
    }
    Ok(text)
}

/// The receiver of one generated Headers member: wrapper `receiver` (0
/// for the constructor) of the Window's store.
pub struct HeadersBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub receiver: u64,
}

impl HeadersBinding<'_> {
    fn With<T>(&self, f: impl FnOnce(&Headers) -> IDLResult<T>) -> IDLResult<T> {
        let object = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| Invalid("Illegal invocation"))?;
        let headers = object
            .AsAny()
            .downcast_ref::<Headers>()
            .ok_or_else(|| Invalid("Illegal invocation"))?;
        f(headers)
    }
    /// Headers::append (headers.cc:75-140).
    fn AppendTo(headers: &Headers, name: &str, value: &str) -> IDLResult<()> {
        let value = FetchHeaderList::NormalizeHeaderValue(value);
        if !FetchHeaderList::IsValidHeaderName(name) {
            return Err(Invalid("Invalid name"));
        }
        if !FetchHeaderList::IsValidHeaderValue(value) {
            return Err(Invalid("Invalid value"));
        }
        let mut list = headers.header_list.borrow_mut();
        let guard = headers.guard;
        let combined = (guard == Guard::NoCors)
            .then(|| list.Get(name))
            .flatten()
            .map(|old| format!("{old}, {value}"));
        if guard.Allows(name, combined.as_deref().unwrap_or(value))? {
            list.Append(name, value);
        }
        Ok(())
    }
    fn ValidName(name: &DOMString) -> IDLResult<String> {
        let name = name.ToText();
        if !FetchHeaderList::IsValidHeaderName(&name) {
            return Err(Invalid("Invalid name"));
        }
        Ok(name)
    }
}

impl HeadersImpl for HeadersBinding<'_> {
    /// Headers::Create + FillWith (headers.cc:52-62, 333-370): a sequence
    /// of name/value pairs, or a record.
    fn Constructor(&mut self, init: Option<HostValue>) -> IDLResult<HostObjectRef> {
        let headers = Headers::Create();
        headers.FillWith(init)?;
        let id = self.store.Allocate();
        self.store.StoreAt(id, headers);
        Ok(HostObjectRef { id })
    }
    fn append(&mut self, name: DOMString, value: DOMString) -> IDLResult<()> {
        self.With(|headers| Self::AppendTo(headers, &name.ToText(), &value.ToText()))
    }
    /// Headers::remove (headers.cc:153-205).
    fn remove(&mut self, key: DOMString) -> IDLResult<()> {
        let name = Self::ValidName(&key)?;
        self.With(|headers| {
            if headers.guard == Guard::Immutable {
                return Err(Invalid("Headers are immutable"));
            }
            headers.header_list.borrow_mut().Remove(&name);
            Ok(())
        })
    }
    fn get(&mut self, key: DOMString) -> IDLResult<Option<DOMString>> {
        let name = Self::ValidName(&key)?;
        self.With(|headers| Ok(headers.header_list.borrow().Get(&name).map(DOMString::Text)))
    }
    fn getSetCookie(&mut self) -> IDLResult<Vec<DOMString>> {
        self.With(|headers| {
            Ok(headers
                .header_list
                .borrow()
                .GetSetCookie()
                .into_iter()
                .map(DOMString::Text)
                .collect())
        })
    }
    fn has(&mut self, key: DOMString) -> IDLResult<bool> {
        let name = Self::ValidName(&key)?;
        self.With(|headers| Ok(headers.header_list.borrow().Has(&name)))
    }
    /// Headers::set (headers.cc:238-300).
    fn set(&mut self, key: DOMString, value: DOMString) -> IDLResult<()> {
        let value = value.ToText();
        let value = FetchHeaderList::NormalizeHeaderValue(&value);
        let name = Self::ValidName(&key)?;
        if !FetchHeaderList::IsValidHeaderValue(value) {
            return Err(Invalid("Invalid value"));
        }
        self.With(|headers| {
            if headers.guard.Allows(&name, value)? {
                headers.header_list.borrow_mut().Set(&name, value);
            }
            Ok(())
        })
    }
    /// HeadersIterationSource (headers.cc:20-48) over the sorted and
    /// combined list, read at the iterator's index each step.
    fn iterationItem(&mut self, index: u32) -> IDLResult<Option<(DOMString, DOMString)>> {
        self.With(|headers| {
            Ok(headers
                .header_list
                .borrow()
                .SortAndCombine()
                .into_iter()
                .nth(index as usize)
                .map(|(name, value)| (DOMString::Text(name), DOMString::Text(value))))
        })
    }
}
