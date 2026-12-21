//! The generated `URLPatternImpl` (idl/url_pattern.idl,
//! url_pattern_init.idl, url_pattern_options.idl) over [`URLPattern`]: the
//! V8URLPattern callbacks of Blink's bindings.
//!
//! A URLPattern is a wrapper of the Window's store ([`URLPatternOwner`]);
//! the facade's `WindowFetch::DispatchGenerated` runs [`DispatchURLPattern`]
//! with the realm runtime, whose intrinsic RegExp (`__urlPatternRegExp`)
//! compiles and matches the component regular expressions. The value
//! conversions ([`InputFromValue`], [`ResultValue`]) are shared with the
//! worker realm's natives (`workers::worker_url_pattern`).

use std::any::Any;
use std::rc::Rc;

use interaction::script::ScriptNativeObject;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptFunction, JavaScriptHostRuntime, JavaScriptNull,
    JavaScriptUndefined,
};
use webapi_bindings::idl::{DOMString, FromIDLValue, IDLContext, IDLException, IDLOperation, IDLResult};

use super::component::URLPatternOptions;
use super::script_regexp::ScriptRegexpRunner;
use super::{URLPattern, URLPatternComponentResult, URLPatternInit, URLPatternInput, URLPatternResult};
use crate::wrapper_store::FetchBindingsHost;

/// A URLPattern wrapper's native object (the ScriptWrappable URLPattern).
pub struct URLPatternOwner {
    pub pattern: URLPattern,
}

impl ScriptNativeObject for URLPatternOwner {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "URLPattern"
    }
}

/// Whether `interface` is URLPattern.
pub fn IsURLPattern(interface: &str) -> bool {
    interface == "URLPattern"
}

/// The URLPatternInput union (USVString or URLPatternInit) as the
/// generated wrapper passes it: a string, or the dictionary's Record
/// (undefined / null convert as the dictionary, Web IDL 3.2.24).
pub fn InputFromValue(value: &HostValue, context: &IDLContext) -> IDLResult<URLPatternInput> {
    match value {
        HostValue::String(text) => Ok(URLPatternInput::String(text.clone())),
        HostValue::String16(units) => Ok(URLPatternInput::String(String::from_utf16_lossy(units))),
        HostValue::Undefined(_) | HostValue::Null(_) => Ok(URLPatternInput::Init(URLPatternInit::default())),
        HostValue::Record(_) => {
            let ctx = IDLContext {
                type_name: "URLPatternInit",
                ..*context
            };
            let init = crate::idl::URLPatternInit::FromIDLValue(value, &ctx)?;
            let text = |member: Option<DOMString>| member.map(|value| value.ToText());
            Ok(URLPatternInput::Init(URLPatternInit {
                protocol: text(init.protocol),
                username: text(init.username),
                password: text(init.password),
                hostname: text(init.hostname),
                port: text(init.port),
                pathname: text(init.pathname),
                search: text(init.search),
                hash: text(init.hash),
                baseURL: text(init.baseURL),
            }))
        }
        _ => Err(context.TypeError("The provided value is not of type '(URLPatternInit or USVString)'.")),
    }
}

/// A URLPatternInit as its JavaScript dictionary: the present members in
/// lexicographic order (Web IDL dictionary-to-ES conversion).
pub fn InitValue(init: &URLPatternInit) -> HostValue {
    let mut fields = Vec::new();
    let members: [(&str, &Option<String>); 9] = [
        ("baseURL", &init.baseURL),
        ("hash", &init.hash),
        ("hostname", &init.hostname),
        ("password", &init.password),
        ("pathname", &init.pathname),
        ("port", &init.port),
        ("protocol", &init.protocol),
        ("search", &init.search),
        ("username", &init.username),
    ];
    for (name, value) in members {
        if let Some(value) = value {
            fields.push((name.to_owned(), HostValue::String(value.clone())));
        }
    }
    HostValue::Record(fields)
}

// url_pattern.cc:259-286 MakeURLPatternComponentResult: a null group value
// is undefined (the record value type is `any`).
fn ComponentResultValue(result: &URLPatternComponentResult) -> HostValue {
    let groups = result
        .groups
        .iter()
        .map(|(name, value)| {
            let value = match value {
                Some(value) => HostValue::String(value.clone()),
                None => HostValue::Undefined(JavaScriptUndefined),
            };
            (name.clone(), value)
        })
        .collect();
    HostValue::Record(vec![
        ("groups".to_owned(), HostValue::Record(groups)),
        ("input".to_owned(), HostValue::String(result.input.clone())),
    ])
}

/// A URLPatternResult as its JavaScript dictionary (members in
/// lexicographic order).
pub fn ResultValue(result: &URLPatternResult) -> HostValue {
    let inputs = result
        .inputs
        .iter()
        .map(|input| match input {
            URLPatternInput::String(text) => HostValue::String(text.clone()),
            URLPatternInput::Init(init) => InitValue(init),
        })
        .collect();
    HostValue::Record(vec![
        ("hash".to_owned(), ComponentResultValue(&result.hash)),
        ("hostname".to_owned(), ComponentResultValue(&result.hostname)),
        ("inputs".to_owned(), HostValue::Array(inputs)),
        ("password".to_owned(), ComponentResultValue(&result.password)),
        ("pathname".to_owned(), ComponentResultValue(&result.pathname)),
        ("port".to_owned(), ComponentResultValue(&result.port)),
        ("protocol".to_owned(), ComponentResultValue(&result.protocol)),
        ("search".to_owned(), ComponentResultValue(&result.search)),
        ("username".to_owned(), ComponentResultValue(&result.username)),
    ])
}

/// The receiver of one generated URLPattern member: wrapper `receiver` of
/// the Window's store (0 for a constructor), with the realm's RegExp.
pub struct URLPatternBinding<'a, 'r> {
    pub store: &'a dyn FetchBindingsHost,
    pub receiver: u64,
    pub regexp: ScriptRegexpRunner<'a, 'r>,
}

impl URLPatternBinding<'_, '_> {
    fn Pattern(&self) -> IDLResult<Rc<URLPatternOwner>> {
        let object = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        let any: Rc<dyn Any> = object;
        any.downcast::<URLPatternOwner>()
            .map_err(|_| IDLException::TypeError("Illegal invocation".into()))
    }

    fn Bind(&self, pattern: URLPattern) -> HostObjectRef {
        let id = self.store.Allocate();
        self.store.StoreAt(id, Rc::new(URLPatternOwner { pattern }));
        HostObjectRef { id }
    }

    fn Context(member: &'static str, operation: IDLOperation) -> IDLContext {
        IDLContext {
            interface: "URLPattern",
            member,
            operation,
            argument: 1,
            type_name: "",
        }
    }

    fn Options(options: &crate::idl::URLPatternOptions) -> URLPatternOptions {
        URLPatternOptions {
            ignore_case: options.ignoreCase,
        }
    }
}

// cpp: third_party/blink/renderer/core/url_pattern/url_pattern.cc
impl crate::idl::URLPatternImpl for URLPatternBinding<'_, '_> {
    /// `new URLPattern(input, baseURL, options)` (url_pattern.cc:372-431).
    fn Constructor(
        &mut self,
        input: HostValue,
        baseURL: DOMString,
        options: crate::idl::URLPatternOptions,
    ) -> IDLResult<HostObjectRef> {
        let input = InputFromValue(&input, &Self::Context("constructor", IDLOperation::Construct))?;
        let base_url = baseURL.ToText();
        let pattern = URLPattern::CreateWithBaseURL(&input, Some(&base_url), &Self::Options(&options), &mut self.regexp)
            .map_err(|message| Self::Context("constructor", IDLOperation::Construct).TypeError(&message))?;
        Ok(self.Bind(pattern))
    }

    /// `new URLPattern(input, options)` (url_pattern.cc:441-452).
    fn Constructor_1(&mut self, input: HostValue, options: crate::idl::URLPatternOptions) -> IDLResult<HostObjectRef> {
        let input = InputFromValue(&input, &Self::Context("constructor", IDLOperation::Construct))?;
        let pattern = URLPattern::Create(&input, &Self::Options(&options), &mut self.regexp)
            .map_err(|message| Self::Context("constructor", IDLOperation::Construct).TypeError(&message))?;
        Ok(self.Bind(pattern))
    }

    /// url_pattern.cc:579-590 test.
    fn test(&mut self, input: HostValue, baseURL: Option<DOMString>) -> IDLResult<bool> {
        let owner = self.Pattern()?;
        let input = InputFromValue(&input, &Self::Context("test", IDLOperation::Call))?;
        let base_url = baseURL.map(|base_url| base_url.ToText());
        owner
            .pattern
            .test(&input, base_url.as_deref(), &mut self.regexp)
            .map_err(|message| Self::Context("test", IDLOperation::Call).TypeError(&message))
    }

    /// url_pattern.cc:592-607 exec: the URLPatternResult, or null.
    fn exec(&mut self, input: HostValue, baseURL: Option<DOMString>) -> IDLResult<HostValue> {
        let owner = self.Pattern()?;
        let input = InputFromValue(&input, &Self::Context("exec", IDLOperation::Call))?;
        let base_url = baseURL.map(|base_url| base_url.ToText());
        let result = owner
            .pattern
            .exec(&input, base_url.as_deref(), &mut self.regexp)
            .map_err(|message| Self::Context("exec", IDLOperation::Call).TypeError(&message))?;
        Ok(match result {
            Some(result) => ResultValue(&result),
            None => HostValue::Null(JavaScriptNull),
        })
    }

    fn protocol(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Pattern()?.pattern.protocol()))
    }
    fn username(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Pattern()?.pattern.username()))
    }
    fn password(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Pattern()?.pattern.password()))
    }
    fn hostname(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Pattern()?.pattern.hostname()))
    }
    fn port(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Pattern()?.pattern.port()))
    }
    fn pathname(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Pattern()?.pattern.pathname()))
    }
    fn search(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Pattern()?.pattern.search()))
    }
    fn hash(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Pattern()?.pattern.hash()))
    }
    /// url_pattern.cc:658-664 hasRegExpGroups.
    fn hasRegExpGroups(&self) -> IDLResult<bool> {
        Ok(self.Pattern()?.pattern.hasRegExpGroups())
    }
}

/// Dispatch one generated URLPattern member on wrapper `receiver` (0 for a
/// constructor) with the realm runtime and its captured RegExp function
/// (`regexp`). `None` when the interface binds no such member.
pub fn DispatchURLPattern(
    store: &dyn FetchBindingsHost,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
    regexp: Option<JavaScriptFunction>,
    runtime: &mut dyn JavaScriptHostRuntime,
) -> Option<HostResult> {
    let mut binding = URLPatternBinding {
        store,
        receiver,
        regexp: ScriptRegexpRunner::new(regexp, runtime),
    };
    crate::idl::DispatchURLPattern(&mut binding, operation, member, arguments)
}
