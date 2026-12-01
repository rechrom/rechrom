//! HTMLOrSVGOrMathMLElement.dataset (a host member of the generated
//! HTMLElement / SVGElement / MathMLElement): each element's one
//! DOMStringMap (`webapi_dom::dataset`) in the Window's store, whose
//! wrapper carries V8DOMStringMap's named-property interceptors
//! (`__dataset*`). Its setter and deleter run the element's attribute
//! mutations, inside the [CEReactions] scope of the named callback.
use super::*;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use webapi_dom::dataset::{self, DatasetDOMStringMap};

/// The Window store's native object of an element's DOMStringMap.
pub(super) struct DatasetObject(pub(super) Rc<DatasetDOMStringMap>);
impl ScriptNativeObject for DatasetObject {
    fn AsAny(&self) -> &dyn std::any::Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "DOMStringMap"
    }
}

/// The named-property callbacks of a DOMStringMap wrapper (getter, setter,
/// query, deleter, enumerator).
pub(super) const DATASET_NAMED_MEMBERS: [&str; 5] = [
    "__datasetGet",
    "__datasetSet",
    "__datasetQuery",
    "__datasetDelete",
    "__datasetKeys",
];

impl DOMJavaScriptBindings {
    fn DatasetOf(&self, holder: HostObjectId) -> Option<Rc<DatasetDOMStringMap>> {
        self.native_store
            .NativeFromValue::<DatasetObject>(&HostValue::Object(HostObjectRef { id: holder }))
            .map(|object| object.0.clone())
    }

    /// The element's dataset ([SameObject]): its named-property wrapper,
    /// created on the first read.
    pub(super) fn PrepareDataset(&self, element: HostObjectId) -> HostContinuation {
        let native = self
            .datasets
            .borrow_mut()
            .entry(element)
            .or_insert_with(|| Rc::new(DatasetDOMStringMap { element }))
            .clone();
        let id = self.native_store.EnsureObject(Rc::new(DatasetObject(native)));
        if !self.dataset_wrappers.borrow_mut().insert(id) {
            return Box::new(move |_| Self::value(HostValue::Object(HostObjectRef { id })));
        }
        let binding = javascript::javascript_runtime::HostNamedPropertiesBinding {
            wrapper: true,
            holder: HostValue::Object(HostObjectRef { id }),
            prototype: self
                .prototypes
                .get("DOMStringMap")
                .cloned()
                .map_or_else(HostValue::default, HostValue::JavaScriptValue),
            getter: DATASET_NAMED_MEMBERS[0].into(),
            setter: DATASET_NAMED_MEMBERS[1].into(),
            query: DATASET_NAMED_MEMBERS[2].into(),
            // V8DOMStringMap::NamedPropertySetterCallback converts the value
            // with NativeValueTraits<IDLString>.
            setter_conversion: javascript::javascript_runtime::HostNamedSetterConversion::DOMString,
            deleter: DATASET_NAMED_MEMBERS[3].into(),
            enumerator: DATASET_NAMED_MEMBERS[4].into(),
        };
        Box::new(move |runtime| runtime.CreateNamedPropertiesObject(&binding))
    }

    /// Element::setAttribute / removeAttribute on the dataset's element
    /// (the DOM area's attribute mutation through this realm's emitter).
    fn DatasetAttribute(&self, element: HostObjectId, member: &str, arguments: &[HostValue]) -> HostResult {
        let operation = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let Some(index) = document.FindNodeById(element) else {
                return Self::type_error("Illegal invocation");
            };
            webapi_dom::element::AttributeOperation(document, index, element, member, arguments)
        };
        webapi_dom::operations::Run(&self.emit_mutation, operation)
    }

    /// One named-property callback of DOMStringMap wrapper `holder`
    /// (dataset_dom_string_map.cc:153-203).
    pub(super) fn CallDataset(
        &mut self,
        holder: HostObjectId,
        member: &str,
        arguments: &[HostValue],
    ) -> HostResult {
        let Some(map) = self.DatasetOf(holder) else {
            return Self::type_error("Illegal invocation");
        };
        let element = map.element;
        if member == "__datasetKeys" {
            let owner = self.document.borrow();
            let names = dataset::Names(owner.GetDocument(), element);
            return Self::value(HostValue::Array(names.into_iter().map(HostValue::String).collect()));
        }
        let name = match arguments.first() {
            Some(HostValue::String(name)) => name.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => return Self::unhandled(),
        };
        match member {
            "__datasetGet" => {
                let owner = self.document.borrow();
                match dataset::Item(owner.GetDocument(), element, &name) {
                    Some(value) => Self::value(HostValue::String(value)),
                    None => Self::unhandled(),
                }
            }
            "__datasetQuery" => {
                let owner = self.document.borrow();
                Self::value(HostValue::Boolean(dataset::Contains(owner.GetDocument(), element, &name)))
            }
            "__datasetSet" => match dataset::SetItemAttribute(&name) {
                Err(message) => HostResult {
                    thrown: Some(self.CreateNativeDOMExceptionValues(
                        HostValue::String("SyntaxError".into()),
                        HostValue::String(message),
                    )),
                    ..Default::default()
                },
                Ok(attribute) => {
                    let value = arguments.get(1).cloned().unwrap_or_default();
                    self.DatasetAttribute(element, "setAttribute", &[HostValue::String(attribute), value])
                }
            },
            "__datasetDelete" => {
                let attribute = {
                    let owner = self.document.borrow();
                    dataset::DeleteItemAttribute(owner.GetDocument(), element, &name)
                };
                match attribute {
                    Some(attribute) => {
                        let result =
                            self.DatasetAttribute(element, "removeAttribute", &[HostValue::String(attribute)]);
                        if result.exception.is_some() || result.thrown.is_some() {
                            return result;
                        }
                        Self::value(HostValue::Boolean(true))
                    }
                    None => Self::value(HostValue::Boolean(false)),
                }
            }
            _ => Self::type_error("Illegal invocation"),
        }
    }
}
