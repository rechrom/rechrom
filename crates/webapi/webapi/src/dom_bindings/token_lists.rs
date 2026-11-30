//! DOMTokenList wrappers (`webapi_dom::dom_token_list`) in the Window's
//! native wrapper store: each element's one list per attribute
//! (Element.classList over `class`, HTMLIFrameElement.sandbox over
//! `sandbox`), the routing of the generated members and the indexed
//! properties.
use super::*;
use interaction::dispatch::bindings::script_invocation::ScriptNativeObject;
use std::any::Any;
use webapi_dom::dom_token_list::{DOMTokenListNative, DispatchDOMTokenList};

struct NativeTokenList(Rc<DOMTokenListNative>);

impl ScriptNativeObject for NativeTokenList {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "DOMTokenList"
    }
}

impl DOMJavaScriptBindings {
    fn TokenList(&self, id: HostObjectId) -> Option<Rc<NativeTokenList>> {
        self.native_abort
            .NativeFromValue(&HostValue::Object(HostObjectRef { id }))
    }

    /// Whether wrapper `receiver` is a DOMTokenList.
    pub(super) fn IsTokenList(&self, receiver: HostObjectId) -> bool {
        self.TokenList(receiver).is_some()
    }

    /// Element `element`'s DOMTokenList over `attribute` ([SameObject]).
    pub(super) fn TokenListFor(&self, element: HostObjectId, attribute: &'static str) -> HostResult {
        if self.node(element).is_none() {
            return Self::type_error("Illegal invocation");
        }
        let native = self
            .token_lists
            .borrow_mut()
            .entry((element, attribute))
            .or_insert_with(|| Rc::new(DOMTokenListNative { element, attribute }))
            .clone();
        let object: Rc<dyn ScriptNativeObject> = Rc::new(NativeTokenList(native));
        let id = self.native_abort.EnsureObject(object);
        Self::value(HostValue::Object(HostObjectRef { id }))
    }

    /// A member of the generated DOMTokenList on wrapper `receiver` (an
    /// index reads `item`). Its setAttribute mutation is emitted after the
    /// document borrow is released. `None` when `receiver` is not a
    /// DOMTokenList.
    pub(super) fn DispatchGeneratedTokenList(
        &self,
        receiver: HostObjectId,
        operation: IDLOperation,
        member: &str,
        arguments: &[HostValue],
    ) -> Option<HostResult> {
        let list = self.TokenList(receiver)?;
        let index = (operation == IDLOperation::Get)
            .then(|| {
                member
                    .parse::<u32>()
                    .ok()
                    .filter(|index| *index != u32::MAX && index.to_string() == member)
            })
            .flatten();
        let index_argument;
        let (operation, member, arguments) = match index {
            Some(index) => {
                index_argument = [HostValue::Number(index as f64)];
                (IDLOperation::Call, "item", &index_argument[..])
            }
            None => (operation, member, arguments),
        };
        let dom_operation = {
            let owner = self.document.borrow();
            DispatchDOMTokenList(owner.GetDocument(), &list.0, operation, member, arguments)
        };
        let Some(dom_operation) = dom_operation else {
            return Some(Self::unhandled());
        };
        let result = webapi_dom::operations::Run(&self.emit_mutation, dom_operation);
        // A missing index is not a property (undefined).
        if index.is_some() && matches!(result.value, HostValue::Null(_)) {
            return Some(Self::unhandled());
        }
        Some(result)
    }
}
