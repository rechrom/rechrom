//! URL and URLSearchParams behind their generated `URLImpl` /
//! `URLSearchParamsImpl` (idl/url.idl, idl/url_file_api.idl,
//! idl/url_search_params.idl). Chromium core/url/url.cc:43-168,
//! url_search_params.cc:52-333 and core/fileapi/url_file_api.cc:22-48.
//!
//! Blink's KURL is the `url` crate's WHATWG URL record here; the URL API
//! attribute getters and setters (DOMURLUtils / DOMURLUtilsReadOnly) are
//! its `quirks` module, which implements the URL Standard's URL class
//! members. The urlencoded parser and serializer are the `form_urlencoded`
//! parser and FormDataEncoder::AddKeyValuePairAsFormData
//! (`fileapi::form_data::EncodeStringAsFormData`, UTF-8, CRLF kept).
//! createObjectURL / revokeObjectURL register in the Document's
//! PublicURLManager (dom::public_url_manager), whose registry the fetch
//! and navigation loaders resolve.
//!
//! Prepared, not routed: the Window bootstrap's script URL and
//! URLSearchParams classes still answer script.

use crate::blob;
use crate::idl::{URLImpl, URLSearchParamsImpl};
use crate::wrapper_store::FetchBindingsHost;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use interaction::dispatch::core::fileapi::{
    blob_url_registry::BlobData, form_data::EncodeStringAsFormData,
};
use javascript::javascript_runtime::{HostObjectRef, HostValue};
use std::{
    any::Any,
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    sync::Arc,
};
use url::{quirks, Url};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

fn Illegal() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

fn Text(text: impl Into<String>) -> DOMString {
    DOMString::Text(text.into())
}

/// URLSearchParams (url_search_params.h): the name-value list and the URL
/// object whose query it updates.
pub struct URLSearchParams {
    params: RefCell<Vec<(String, String)>>,
    /// url_object_: Blink traces it; the URL owns this object strongly
    /// ([SameObject] searchParams), so the back edge is weak here.
    url_object: RefCell<Weak<URL>>,
}

impl URLSearchParams {
    /// URLSearchParams::URLSearchParams(query_string, url_object)
    /// (url_search_params.cc:96-100).
    pub fn new(query_string: &str, url_object: Weak<URL>) -> Rc<Self> {
        let params = Rc::new(Self {
            params: RefCell::new(Vec::new()),
            url_object: RefCell::new(url_object),
        });
        if !query_string.is_empty() {
            params.SetInputWithoutUpdate(query_string);
        }
        params
    }
    /// The name-value list (Params()).
    pub fn Params(&self) -> Vec<(String, String)> {
        self.params.borrow().clone()
    }
    /// URLSearchParams::SetInputWithoutUpdate (url_search_params.cc:136-
    /// 166): the application/x-www-form-urlencoded parser, DecodeString
    /// replacing '+' before UTF-8 percent decoding.
    pub fn SetInputWithoutUpdate(&self, query_string: &str) {
        *self.params.borrow_mut() = url::form_urlencoded::parse(query_string.as_bytes())
            .map(|(name, value)| (name.into_owned(), value.into_owned()))
            .collect();
    }
    /// URLSearchParams::RunUpdateSteps (url_search_params.cc:122-129).
    fn RunUpdateSteps(&self) {
        let Some(url) = self.url_object.borrow().upgrade() else {
            return;
        };
        if url.is_in_update.get() {
            return;
        }
        url.SetSearchInternal(&self.ToString());
    }
    /// URLSearchParams::toString / EncodeAsFormData (url_search_params.cc:
    /// 168-172, 313-319): each pair through FormDataEncoder::
    /// AddKeyValuePairAsFormData (UTF-8, kDoNotNormalizeCRLF).
    pub fn ToString(&self) -> String {
        let mut encoded = Vec::new();
        for (name, value) in self.params.borrow().iter() {
            if !encoded.is_empty() {
                encoded.push(b'&');
            }
            EncodeStringAsFormData(&mut encoded, name.as_bytes(), false);
            encoded.push(b'=');
            EncodeStringAsFormData(&mut encoded, value.as_bytes(), false);
        }
        String::from_utf8(encoded).expect("form encoding is ASCII")
    }
    /// URLSearchParams::ToEncodedFormData (url_search_params.cc:321-325):
    /// the request body bytes.
    pub fn ToEncodedFormData(&self) -> Vec<u8> {
        self.ToString().into_bytes()
    }
}

impl ScriptNativeObject for URLSearchParams {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "URLSearchParams"
    }
}

/// URL (url.h): the parsed URL record and its searchParams object.
pub struct URL {
    url: RefCell<Url>,
    search_params: RefCell<Option<Rc<URLSearchParams>>>,
    is_in_update: Cell<bool>,
}

impl URL {
    pub fn new(url: Url) -> Rc<Self> {
        Rc::new(Self {
            url: RefCell::new(url),
            search_params: RefCell::new(None),
            is_in_update: Cell::new(false),
        })
    }
    /// The URL record (Url()).
    pub fn Url(&self) -> Url {
        self.url.borrow().clone()
    }
    /// URL::Update (url.cc:146-148).
    fn Update(&self) {
        let query = self.url.borrow().query().unwrap_or_default().to_owned();
        self.UpdateSearchParams(&query);
    }
    /// URL::UpdateSearchParams (url.cc:150-161).
    fn UpdateSearchParams(&self, query_string: &str) {
        let Some(params) = self.search_params.borrow().clone() else {
            return;
        };
        self.is_in_update.set(true);
        params.SetInputWithoutUpdate(query_string);
        self.is_in_update.set(false);
    }
    /// URL::SetSearchInternal (url.h): DOMURLUtils::setSearch without the
    /// searchParams update (the URL Standard's URLSearchParams update steps:
    /// an empty serialization sets the query to null).
    fn SetSearchInternal(&self, value: &str) {
        quirks::set_search(&mut *self.url.borrow_mut(), value);
    }
}

impl ScriptNativeObject for URL {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "URL"
    }
    /// URL::Trace (url.cc:73-76): the searchParams object.
    fn VisitNativeObjects(&self, visit: &mut dyn FnMut(Rc<dyn ScriptNativeObject>)) {
        if let Some(params) = self.search_params.borrow().clone() {
            visit(params);
        }
    }
}

/// The receiver of one generated URL / URLSearchParams member: wrapper
/// `receiver` (0 for a constructor or static operation) of the Window's
/// store.
pub struct URLBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    /// The facade's cryptographic random source (base::RandBytes), for the
    /// UUID of PublicURLManager::RegisterURL.
    pub random_bytes: &'a dyn Fn(&mut [u8]),
    pub receiver: u64,
}

/// base::Uuid::GenerateRandomV4 (base/uuid.cc): 16 random bytes with the
/// version (4) and variant (10) bits, lowercase 8-4-4-4-12 hex.
pub fn GenerateRandomV4(random_bytes: &dyn Fn(&mut [u8])) -> String {
    let mut bytes = [0u8; 16];
    random_bytes(&mut bytes);
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

impl URLBinding<'_> {
    fn URL(&self) -> IDLResult<Rc<URL>> {
        let object: Rc<dyn Any> = self.store.ScriptObject(self.receiver).ok_or_else(Illegal)?;
        object.downcast::<URL>().map_err(|_| Illegal())
    }
    fn Params(&self) -> IDLResult<Rc<URLSearchParams>> {
        let object: Rc<dyn Any> = self.store.ScriptObject(self.receiver).ok_or_else(Illegal)?;
        object.downcast::<URLSearchParams>().map_err(|_| Illegal())
    }
    fn Bind(&self, object: Rc<dyn ScriptNativeObject>) -> HostObjectRef {
        let id = self.store.Allocate();
        self.store.StoreAt(id, object);
        HostObjectRef { id }
    }
    fn Get(&self, read: impl FnOnce(&Url) -> String) -> IDLResult<DOMString> {
        let url = self.URL()?;
        let text = read(&*url.url.borrow());
        Ok(Text(text))
    }
    /// A DOMURLUtils setter: the URL Standard's setter on the record, then
    /// URL::Update (the searchParams list follows the new query).
    fn Set(&self, write: impl FnOnce(&mut Url)) -> IDLResult<()> {
        let url = self.URL()?;
        write(&mut *url.url.borrow_mut());
        url.Update();
        Ok(())
    }
    /// KURL(base_url, input): `input` parsed against `base`.
    fn Parse(input: &str, base: Option<&Url>) -> Option<Url> {
        Url::options().base_url(base).parse(input).ok()
    }
    /// The PublicURLManager of the Window's Document.
    fn WithPublicURLManager<T>(
        &self,
        f: impl FnOnce(&dom::public_url_manager::PublicURLManager) -> T,
    ) -> Option<T> {
        let document = self.store.Document()?;
        let document = document.borrow();
        let manager: &dom::public_url_manager::PublicURLManager =
            document.GetDocument().SecurityContext().PublicURLManager();
        Some(f(manager))
    }
}

impl URLImpl for URLBinding<'_> {
    /// URL::Create (url.cc:43-67): a base that does not parse is a
    /// TypeError; so is an input that does not parse against it.
    fn Constructor(&mut self, url: DOMString, base: Option<DOMString>) -> IDLResult<HostObjectRef> {
        let base = match base {
            Some(base) => Some(
                Self::Parse(&base.ToText(), None)
                    .ok_or_else(|| IDLException::TypeError("Invalid base URL".into()))?,
            ),
            None => None,
        };
        let parsed = Self::Parse(&url.ToText(), base.as_ref())
            .ok_or_else(|| IDLException::TypeError("Invalid URL".into()))?;
        Ok(self.Bind(URL::new(parsed)))
    }
    /// URL::parse (url.cc:79-100).
    fn parse(&mut self, url: DOMString, base: Option<DOMString>) -> IDLResult<Option<HostObjectRef>> {
        let base = match base {
            Some(base) => match Self::Parse(&base.ToText(), None) {
                Some(base) => Some(base),
                None => return Ok(None),
            },
            None => None,
        };
        Ok(Self::Parse(&url.ToText(), base.as_ref()).map(|parsed| self.Bind(URL::new(parsed))))
    }
    /// URL::canParse (url.cc:102-112).
    fn canParse(&mut self, url: DOMString, base: Option<DOMString>) -> IDLResult<bool> {
        Ok(match base {
            Some(base) => Self::Parse(&base.ToText(), None)
                .is_some_and(|base| Self::Parse(&url.ToText(), Some(&base)).is_some()),
            None => Self::Parse(&url.ToText(), None).is_some(),
        })
    }
    fn href(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::href(url).to_owned())
    }
    /// URL::setHref (url.cc:114-122): an absolute URL, or a TypeError.
    fn setHref(&mut self, value: DOMString) -> IDLResult<()> {
        let parsed = Self::Parse(&value.ToText(), None)
            .ok_or_else(|| IDLException::TypeError("Invalid URL".into()))?;
        let url = self.URL()?;
        *url.url.borrow_mut() = parsed;
        url.Update();
        Ok(())
    }
    fn origin(&self) -> IDLResult<DOMString> {
        self.Get(quirks::origin)
    }
    fn protocol(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::protocol(url).to_owned())
    }
    fn setProtocol(&mut self, value: DOMString) -> IDLResult<()> {
        self.Set(|url| {
            let _ = quirks::set_protocol(url, &value.ToText());
        })
    }
    fn username(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::username(url).to_owned())
    }
    fn setUsername(&mut self, value: DOMString) -> IDLResult<()> {
        self.Set(|url| {
            let _ = quirks::set_username(url, &value.ToText());
        })
    }
    fn password(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::password(url).to_owned())
    }
    fn setPassword(&mut self, value: DOMString) -> IDLResult<()> {
        self.Set(|url| {
            let _ = quirks::set_password(url, &value.ToText());
        })
    }
    fn host(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::host(url).to_owned())
    }
    fn setHost(&mut self, value: DOMString) -> IDLResult<()> {
        self.Set(|url| {
            let _ = quirks::set_host(url, &value.ToText());
        })
    }
    fn hostname(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::hostname(url).to_owned())
    }
    fn setHostname(&mut self, value: DOMString) -> IDLResult<()> {
        self.Set(|url| {
            let _ = quirks::set_hostname(url, &value.ToText());
        })
    }
    fn port(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::port(url).to_owned())
    }
    fn setPort(&mut self, value: DOMString) -> IDLResult<()> {
        self.Set(|url| {
            let _ = quirks::set_port(url, &value.ToText());
        })
    }
    fn pathname(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::pathname(url).to_owned())
    }
    fn setPathname(&mut self, value: DOMString) -> IDLResult<()> {
        self.Set(|url| quirks::set_pathname(url, &value.ToText()))
    }
    fn search(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::search(url).to_owned())
    }
    /// URL::setSearch (url.cc:124-131): the query, then the searchParams
    /// list from the value without its leading '?'.
    fn setSearch(&mut self, value: DOMString) -> IDLResult<()> {
        let value = value.ToText();
        let url = self.URL()?;
        quirks::set_search(&mut *url.url.borrow_mut(), &value);
        url.UpdateSearchParams(value.strip_prefix('?').unwrap_or(&value));
        Ok(())
    }
    /// URL::searchParams (url.cc:139-144): created once over the query.
    fn searchParams(&self) -> IDLResult<HostObjectRef> {
        let url = self.URL()?;
        let params = url
            .search_params
            .borrow_mut()
            .get_or_insert_with(|| {
                let query = url.url.borrow().query().unwrap_or_default().to_owned();
                URLSearchParams::new(&query, Rc::downgrade(&url))
            })
            .clone();
        let id = self.store.EnsureObject(params);
        self.store.Trace(url);
        Ok(HostObjectRef { id })
    }
    fn hash(&self) -> IDLResult<DOMString> {
        self.Get(|url| quirks::hash(url).to_owned())
    }
    fn setHash(&mut self, value: DOMString) -> IDLResult<()> {
        self.Set(|url| quirks::set_hash(url, &value.ToText()))
    }
    fn toJSON(&mut self) -> IDLResult<DOMString> {
        self.href()
    }
    /// URLFileAPI::createObjectURL (url_file_api.cc:22-31): URL::
    /// CreatePublicURL registers the Blob's data in the PublicURLManager.
    fn createObjectURL(&mut self, blob: HostObjectRef) -> IDLResult<DOMString> {
        let blob = blob::FromValue(self.store, &HostValue::Object(blob)).ok_or_else(|| {
            IDLException::TypeError(
                "Failed to execute 'createObjectURL' on 'URL': parameter 1 is not of type 'Blob'."
                    .into(),
            )
        })?;
        let data = Arc::new(BlobData {
            bytes: blob.Bytes()?,
            content_type: blob.Type().to_owned(),
        });
        let uuid = GenerateRandomV4(self.random_bytes);
        Ok(Text(
            self.WithPublicURLManager(|manager| manager.RegisterURL(&uuid, data))
                .unwrap_or_default(),
        ))
    }
    /// URLFileAPI::revokeObjectURL (url_file_api.cc:34-48).
    fn revokeObjectURL(&mut self, url: DOMString) -> IDLResult<()> {
        let url = url.ToText();
        self.WithPublicURLManager(|manager| manager.Revoke(&url));
        Ok(())
    }
}

impl URLSearchParamsImpl for URLBinding<'_> {
    /// URLSearchParams::Create (url_search_params.cc:52-95): a USVString
    /// without its leading '?', a sequence of pairs, or a record.
    fn Constructor(&mut self, init: HostValue) -> IDLResult<HostObjectRef> {
        let params = URLSearchParams::new("", Weak::new());
        match init {
            HostValue::String(text) => {
                params.SetInputWithoutUpdate(text.strip_prefix('?').unwrap_or(&text))
            }
            HostValue::String16(units) => {
                let text = String::from_utf16_lossy(&units);
                params.SetInputWithoutUpdate(text.strip_prefix('?').unwrap_or(&text))
            }
            HostValue::Array(pairs) => {
                let mut list = Vec::with_capacity(pairs.len());
                for pair in pairs {
                    let HostValue::Array(pair) = pair else {
                        return Err(Self::PairError());
                    };
                    let [name, value] = pair.as_slice() else {
                        return Err(Self::PairError());
                    };
                    list.push((Self::USV(name), Self::USV(value)));
                }
                *params.params.borrow_mut() = list;
            }
            HostValue::Record(entries) => {
                *params.params.borrow_mut() = entries
                    .into_iter()
                    .map(|(name, value)| (name, Self::USV(&value)))
                    .collect();
            }
            HostValue::Undefined(_) => {}
            _ => {
                return Err(IDLException::TypeError(
                    "Failed to construct 'URLSearchParams': The provided value is not of type '(record<USVString, USVString> or sequence<sequence<USVString>> or USVString)'."
                        .into(),
                ))
            }
        }
        Ok(self.Bind(params))
    }
    fn size(&self) -> IDLResult<u32> {
        Ok(self.Params()?.params.borrow().len() as u32)
    }
    /// URLSearchParams::append (url_search_params.cc:178-182).
    fn append(&mut self, name: DOMString, value: DOMString) -> IDLResult<()> {
        let params = self.Params()?;
        params.params.borrow_mut().push((name.ToText(), value.ToText()));
        params.RunUpdateSteps();
        Ok(())
    }
    /// URLSearchParams::deleteAllWithNameOrTuple (url_search_params.cc:
    /// 184-219), URLSearchParamsHasAndDeleteMultipleArgs enabled.
    fn deleteAllWithNameOrTuple(&mut self, name: DOMString, value: Option<DOMString>) -> IDLResult<()> {
        let params = self.Params()?;
        let (name, value) = (name.ToText(), value.map(|value| value.ToText()));
        params
            .params
            .borrow_mut()
            .retain(|(n, v)| !(*n == name && value.as_ref().is_none_or(|value| v == value)));
        params.RunUpdateSteps();
        Ok(())
    }
    /// URLSearchParams::get (url_search_params.cc:221-228).
    fn get(&mut self, name: DOMString) -> IDLResult<Option<DOMString>> {
        let name = name.ToText();
        Ok(self
            .Params()?
            .params
            .borrow()
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, value)| Text(value.clone())))
    }
    /// URLSearchParams::getAll (url_search_params.cc:230-238).
    fn getAll(&mut self, name: DOMString) -> IDLResult<Vec<DOMString>> {
        let name = name.ToText();
        Ok(self
            .Params()?
            .params
            .borrow()
            .iter()
            .filter(|(n, _)| *n == name)
            .map(|(_, value)| Text(value.clone()))
            .collect())
    }
    /// URLSearchParams::has (url_search_params.cc:240-276).
    fn has(&mut self, name: DOMString, value: Option<DOMString>) -> IDLResult<bool> {
        let (name, value) = (name.ToText(), value.map(|value| value.ToText()));
        Ok(self
            .Params()?
            .params
            .borrow()
            .iter()
            .any(|(n, v)| *n == name && value.as_ref().is_none_or(|value| v == value)))
    }
    /// URLSearchParams::set (url_search_params.cc:278-301): the first pair
    /// named `name` takes `value` and the others are removed; none appends.
    fn set(&mut self, name: DOMString, value: DOMString) -> IDLResult<()> {
        let params = self.Params()?;
        let (name, value) = (name.ToText(), value.ToText());
        {
            let mut list = params.params.borrow_mut();
            let mut found = false;
            list.retain_mut(|(n, v)| {
                if *n != name {
                    return true;
                }
                if found {
                    return false;
                }
                found = true;
                *v = value.clone();
                true
            });
            if !found {
                list.push((name, value));
            }
        }
        params.RunUpdateSteps();
        Ok(())
    }
    /// URLSearchParams::sort (url_search_params.cc:303-306): a stable sort
    /// by name in UTF-16 code unit order (CodeUnitCompareLessThan).
    fn sort(&mut self) -> IDLResult<()> {
        let params = self.Params()?;
        params
            .params
            .borrow_mut()
            .sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
        params.RunUpdateSteps();
        Ok(())
    }
    /// URLSearchParamsIterationSource::FetchNextItem
    /// (url_search_params.cc:23-31): the pair at `index` of the current
    /// list.
    fn iterationItem(&mut self, index: u32) -> IDLResult<Option<(DOMString, DOMString)>> {
        Ok(self
            .Params()?
            .params
            .borrow()
            .get(index as usize)
            .map(|(name, value)| (Text(name.clone()), Text(value.clone()))))
    }
    fn stringifier(&mut self) -> IDLResult<DOMString> {
        Ok(Text(self.Params()?.ToString()))
    }
}

impl URLBinding<'_> {
    fn PairError() -> IDLException {
        IDLException::TypeError(
            "Failed to construct 'URLSearchParams': Sequence initializer must only contain pair elements"
                .into(),
        )
    }
    /// A converted USVString of the init union.
    fn USV(value: &HostValue) -> String {
        match value {
            HostValue::String(text) => text.clone(),
            HostValue::String16(units) => String::from_utf16_lossy(units),
            _ => String::new(),
        }
    }
}
