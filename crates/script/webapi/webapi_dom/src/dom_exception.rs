//! The DOM engine's exception kinds as thrown DOMExceptions (moved from
//! `DOMJavaScriptBindings::popup_error` and `RangeError` in
//! crates/script/webapi/webapi/src/dom_bindings.rs). Blink core/dom throws through
//! ExceptionState::ThrowDOMException with a DOMExceptionCode
//! (core/dom/dom_exception.cc); kinds without a DOMException name become a
//! TypeError, as before.

use javascript::javascript_runtime::HostResult;

/// The DOMException name of a DOM engine exception kind, or `None` when the
/// kind is thrown as a TypeError.
pub fn DOMExceptionName(kind: dom::error::DOMExceptionKind) -> Option<&'static str> {
    Some(match kind {
        dom::error::DOMExceptionKind::NotSupportedError => "NotSupportedError",
        dom::error::DOMExceptionKind::InvalidNodeType => "InvalidNodeTypeError",
        dom::error::DOMExceptionKind::IndexSizeError => "IndexSizeError",
        dom::error::DOMExceptionKind::NotFoundError => "NotFoundError",
        dom::error::DOMExceptionKind::InvalidStateError => "InvalidStateError",
        dom::error::DOMExceptionKind::HierarchyRequestError => "HierarchyRequestError",
        _ => return None,
    })
}

/// Throw `error` to script: a DOMException record for named kinds,
/// otherwise a TypeError carrying the engine's message.
pub fn ThrowDOMException(error: &dom::error::DOMException) -> HostResult {
    match DOMExceptionName(error.kind) {
        Some(name) => webapi_bindings::dom_exception::DOMExceptionRecord(name, error.message),
        None => webapi_bindings::host_result::type_error(error.message),
    }
}

/// Range boundary errors (core/dom/range.cc) throw through the same mapping.
pub fn ThrowRangeError(error: dom::DOMRangeError) -> HostResult {
    ThrowDOMException(&dom::error::DOMException::from(error))
}

// ---------------------------------------------------------------------------
// DOMException itself (wave B2 group 4, routed): Chromium
// core/dom/dom_exception.cc at 6c1d401f (kDOMExceptionEntryTable,
// DOMException::Create, the legacy code) and idl/dom_exception.idl, bound
// through the generated `DOMExceptionImpl`. The generated interface object
// is the realm's DOMException (its prototype's [[Prototype]] is
// %Error.prototype%, Web IDL 3.14.1; emit_js sets it), so the DOM
// bootstrap's own `new DOMException(...)` (ExceptionState::
// ThrowDOMException records, `idlRaise`) constructs the generated one. The
// facade's native DOMException record holds the values.

use javascript::javascript_runtime::HostObjectRef;
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};

/// One kDOMExceptionEntryTable row (dom_exception.cc:41-159): the name,
/// the legacy code (ToLegacyErrorCode: 0 outside kLegacyErrorCodeMin..Max)
/// and the default message.
pub struct DOMExceptionEntry {
    pub name: &'static str,
    pub legacy_code: u16,
    pub message: &'static str,
}

const fn Entry(name: &'static str, legacy_code: u16, message: &'static str) -> DOMExceptionEntry {
    DOMExceptionEntry {
        name,
        legacy_code,
        message,
    }
}

/// kDOMExceptionEntryTable (dom_exception.cc:41-159).
pub const DOM_EXCEPTION_ENTRY_TABLE: &[DOMExceptionEntry] = &[
    Entry("IndexSizeError", 1, "Index or size was negative, or greater than the allowed value."),
    Entry("HierarchyRequestError", 3, "A Node was inserted somewhere it doesn't belong."),
    Entry(
        "WrongDocumentError",
        4,
        "A Node was used in a different document than the one that created it (that doesn't support it).",
    ),
    Entry("InvalidCharacterError", 5, "The string contains invalid characters."),
    Entry(
        "NoModificationAllowedError",
        7,
        "An attempt was made to modify an object where modifications are not allowed.",
    ),
    Entry(
        "NotFoundError",
        8,
        "An attempt was made to reference a Node in a context where it does not exist.",
    ),
    Entry(
        "NotSupportedError",
        9,
        "The implementation did not support the requested type of object or operation.",
    ),
    Entry(
        "InUseAttributeError",
        10,
        "An attempt was made to add an attribute that is already in use elsewhere.",
    ),
    Entry(
        "InvalidStateError",
        11,
        "An attempt was made to use an object that is not, or is no longer, usable.",
    ),
    Entry("SyntaxError", 12, "An invalid or illegal string was specified."),
    Entry("InvalidModificationError", 13, "The object can not be modified in this way."),
    Entry(
        "NamespaceError",
        14,
        "An attempt was made to create or change an object in a way which is incorrect with regard to namespaces.",
    ),
    Entry(
        "InvalidAccessError",
        15,
        "A parameter or an operation was not supported by the underlying object.",
    ),
    Entry(
        "TypeMismatchError",
        17,
        "The type of an object was incompatible with the expected type of the parameter associated to the object.",
    ),
    Entry(
        "SecurityError",
        18,
        "An attempt was made to break through the security policy of the user agent.",
    ),
    Entry("NetworkError", 19, "A network error occurred."),
    Entry("AbortError", 20, "The user aborted a request."),
    Entry(
        "URLMismatchError",
        21,
        "A worker global scope represented an absolute URL that is not equal to the resulting absolute URL.",
    ),
    Entry(
        "QuotaExceededError",
        22,
        "An attempt was made to add something to storage that exceeded the quota.",
    ),
    Entry("TimeoutError", 23, "A timeout occurred."),
    Entry(
        "InvalidNodeTypeError",
        24,
        "The supplied node is invalid or has an invalid ancestor for this operation.",
    ),
    Entry("DataCloneError", 25, "An object could not be cloned."),
    Entry(
        "EncodingError",
        0,
        "A URI supplied to the API was malformed, or the resulting Data URL has exceeded the URL length limitations for Data URLs.",
    ),
    Entry(
        "NotReadableError",
        0,
        "The requested file could not be read, typically due to permission problems that have occurred after a reference to a file was acquired.",
    ),
    Entry(
        "UnknownError",
        0,
        "The operation failed for an unknown transient reason (e.g. out of memory).",
    ),
    Entry(
        "ConstraintError",
        0,
        "A mutation operation in the transaction failed because a constraint was not satisfied.",
    ),
    Entry("DataError", 0, "The data provided does not meet requirements."),
    Entry(
        "TransactionInactiveError",
        0,
        "A request was placed against a transaction which is either currently not active, or which is finished.",
    ),
    Entry("ReadOnlyError", 0, "A write operation was attempted in a read-only transaction."),
    Entry(
        "VersionError",
        0,
        "An attempt was made to open a database using a lower version than the existing version.",
    ),
    Entry("OperationError", 0, "The operation failed for an operation-specific reason"),
    Entry(
        "NotAllowedError",
        0,
        "The request is not allowed by the user agent or the platform in the current context.",
    ),
    Entry("OptOutError", 0, "The user opted out of the process."),
    Entry(
        "PathExistsError",
        0,
        "An attempt was made to create a file or directory where an element already exists.",
    ),
    Entry("PermissionDeniedError", 0, "User or security policy denied the request."),
    Entry("BreakError", 0, "A break condition has been detected."),
    Entry("BufferOverrunError", 0, "A buffer overrun has been detected."),
    Entry("FramingError", 0, "A framing error has been detected."),
    Entry("ParityError", 0, "A parity error has been detected."),
    Entry("WebTransportError", 0, "The WebTransport operation failed."),
    Entry("SmartCardError", 0, "A Smart Card operation failed."),
    Entry("GPUPipelineError", 0, "A WebGPU pipeline creation failed."),
    Entry("OverconstrainedError", 0, "The desired set of constraints/capabilities cannot be met."),
    Entry(
        "IdentityCredentialError",
        0,
        "An attempt to retrieve an IdentityCredential has failed.",
    ),
    Entry("WebSocketError", 0, "The WebSocket connection was closed."),
];

/// FindLegacyErrorCode (dom_exception.cc:177-183): the legacy code of
/// `name`, 0 for a name without one (or not in the table).
pub fn FindLegacyErrorCode(name: &str) -> u16 {
    DOM_EXCEPTION_ENTRY_TABLE
        .iter()
        .find(|entry| entry.name == name)
        .map_or(0, |entry| entry.legacy_code)
}

/// DOMException::GetErrorMessage (dom_exception.cc:203-210) by name: the
/// default message of a known name.
pub fn DefaultErrorMessage(name: &str) -> Option<&'static str> {
    DOM_EXCEPTION_ENTRY_TABLE
        .iter()
        .find(|entry| entry.name == name)
        .map(|entry| entry.message)
}

/// A DOMException's native state (dom_exception.h: legacy_code_, name_,
/// sanitized_message_). The facade's DOMException record holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct DOMExceptionValues {
    pub legacy_code: u16,
    pub name: DOMString,
    pub message: DOMString,
}

impl DOMExceptionValues {
    /// DOMException::Create(message, name) (dom_exception.cc:185-190), the
    /// `new DOMException(message = "", name = "Error")` constructor: any
    /// name is kept; the code is its legacy code.
    pub fn Create(message: DOMString, name: DOMString) -> Self {
        Self {
            legacy_code: FindLegacyErrorCode(&name.ToText()),
            name,
            message,
        }
    }
}

/// One generated DOMException member (`DOMExceptionImpl`): the constructor
/// builds the values and `create` makes the facade's native record of
/// them; the attributes read the receiver's values.
pub struct DOMExceptionBinding<'a> {
    /// The receiver's values (`None`: not a DOMException, an illegal
    /// invocation; a constructor has none).
    pub exception: Option<&'a DOMExceptionValues>,
    /// DOMException::Create's wrapper (the facade's native record).
    pub create: Option<&'a dyn Fn(DOMExceptionValues) -> HostObjectRef>,
}

impl DOMExceptionBinding<'_> {
    fn Exception(&self) -> IDLResult<&DOMExceptionValues> {
        self.exception
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
}

// cpp: third_party/blink/renderer/core/dom/dom_exception.cc
impl crate::idl::DOMExceptionImpl for DOMExceptionBinding<'_> {
    /// `constructor(optional DOMString message = "", optional DOMString
    /// name = "Error")`: DOMException::Create (dom_exception.cc:185-190).
    fn Constructor(&mut self, message: DOMString, name: DOMString) -> IDLResult<HostObjectRef> {
        let create = self
            .create
            .ok_or_else(|| IDLException::TypeError("Illegal constructor".into()))?;
        Ok(create(DOMExceptionValues::Create(message, name)))
    }
    /// `readonly attribute unsigned short code` (the legacy code).
    fn code(&self) -> IDLResult<u16> {
        Ok(self.Exception()?.legacy_code)
    }
    /// `readonly attribute DOMString name`.
    fn name(&self) -> IDLResult<DOMString> {
        Ok(self.Exception()?.name.clone())
    }
    /// `readonly attribute DOMString message`.
    fn message(&self) -> IDLResult<DOMString> {
        Ok(self.Exception()?.message.clone())
    }
}

/// Dispatch one generated DOMException member.
pub fn DispatchDOMException(
    binding: &mut DOMExceptionBinding<'_>,
    operation: IDLOperation,
    member: &str,
    arguments: &[javascript::javascript_runtime::HostValue],
) -> Option<HostResult> {
    crate::idl::DispatchDOMException(binding, operation, member, arguments)
}
