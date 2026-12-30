//! Native DOMException records (webapi_dom dom_exception.idl): the
//! generated constructor, its attributes and the records the areas'
//! exceptions create (DOMException::Create, dom_exception.cc:185-190).
use super::*;

impl DOMJavaScriptBindings {
    /// The generated DOMException constructor (`__idlConstruct`): the
    /// generated dispatch applies the defaults (message "", name "Error")
    /// and webapi_dom's DOMException::Create makes the native record, whose
    /// stack the continuation captures.
    pub(super) fn PrepareDOMExceptionConstructor(&self, arguments: &[HostValue]) -> HostContinuation {
        use webapi_dom::dom_exception::{DOMExceptionBinding, DOMExceptionValues};
        let created = RefCell::new(None);
        let create = |values: DOMExceptionValues| {
            let name = Self::DOMStringValue(&values.name);
            let message = Self::DOMStringValue(&values.message);
            let value = self.CreateNativeDOMExceptionValues(name.clone(), message.clone());
            let HostValue::Object(object) = value else {
                unreachable!("a DOMException record is a host object");
            };
            *created.borrow_mut() = Some((value, name, message));
            object
        };
        let result = webapi_dom::dom_exception::DispatchDOMException(
            &mut DOMExceptionBinding {
                exception: None,
                create: Some(&create),
            },
            IDLOperation::Construct,
            "constructor",
            arguments,
        )
        .unwrap_or_else(|| Self::type_error("Illegal constructor"));
        let created = created.into_inner();
        Box::new(move |runtime| match created {
            Some((value, name, message)) => runtime.CaptureExceptionStack(&value, &name, &message),
            None => result,
        })
    }
    /// A generated DOMException attribute (code / name / message) on
    /// native DOMException record `receiver`.
    pub(super) fn DOMExceptionMember(&self, receiver: HostObjectId, member: &str) -> HostResult {
        use webapi_dom::dom_exception::{DOMExceptionBinding, DOMExceptionValues};
        let values = {
            let records = self.records.borrow();
            let Some(fields) = records.get(&receiver) else {
                return Self::type_error("Illegal invocation");
            };
            let text = |field: &str| match fields.get(field) {
                Some(HostValue::String(text)) => webapi_bindings::idl::DOMString::Text(text.clone()),
                Some(HostValue::String16(units)) => webapi_bindings::idl::DOMString::FromUnits(units),
                _ => Default::default(),
            };
            DOMExceptionValues {
                legacy_code: match fields.get("code") {
                    Some(HostValue::Number(code)) => *code as u16,
                    _ => 0,
                },
                name: text("name"),
                message: text("message"),
            }
        };
        webapi_dom::dom_exception::DispatchDOMException(
            &mut DOMExceptionBinding {
                exception: Some(&values),
                create: None,
            },
            IDLOperation::Get,
            member,
            &[],
        )
        .unwrap_or_else(|| Self::type_error("Native attribute is not implemented"))
    }
    /// A DOMString as the host value the native records hold.
    pub(super) fn DOMStringValue(value: &webapi_bindings::idl::DOMString) -> HostValue {
        match value.Units() {
            Some(units) => HostValue::String16(units),
            None => HostValue::String(value.ToText()),
        }
    }
    pub(super) fn CreateNativeDOMExceptionValues(&self, name: HostValue, message: HostValue) -> HostValue {
        Self::CreateDOMExceptionRecord(
            &self.next_collection_id,
            &self.native_record_classes,
            &self.records,
            &self.host_graph,
            name,
            message,
        )
    }
    pub(super) fn CreateDOMExceptionRecord(
        next_id: &Cell<u64>,
        classes: &RefCell<HashMap<u64, &'static str>>,
        records: &RefCell<foundation::IdMap<u64, HashMap<String, HostValue>>>,
        graph: &DOMHostGraph,
        name: HostValue,
        message: HostValue,
    ) -> HostValue {
        let store_record = |id, fields| {
            graph.Record(id, &fields);
            records.borrow_mut().insert(id, fields);
        };
        let decoded_name = match &name {
            HostValue::String(value) => Some(value.clone()),
            HostValue::String16(value) => String::from_utf16(value).ok(),
            _ => unreachable!("DOMException name was converted by Web IDL"),
        };
        // DOMException::Create (dom_exception.cc:185-190): the legacy code of
        // the name (kDOMExceptionEntryTable), 0 for any other name.
        let code = webapi_dom::dom_exception::FindLegacyErrorCode(decoded_name.as_deref().unwrap_or(""));
        let id = {
            let id = next_id.get();
            next_id.set(id + 1);
            id
        };
        classes.borrow_mut().insert(id, "DOMException");
        store_record(
            id,
            HashMap::from([
                ("name".into(), name),
                ("message".into(), message),
                ("code".into(), HostValue::Number(f64::from(code))),
            ]),
        );
        HostValue::Object(HostObjectRef { id })
    }
}
