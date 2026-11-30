//! The generated interfaces of this area (`idl`): their registration
//! entries, the receiver brand checks (Blink's WrapperTypeInfo check of the
//! generated callbacks) and the selection of each interface's native
//! implementation. The facade registers `INTERFACES` and, for a member a
//! registered interface declares, calls `Dispatch` with the declaring
//! interface the receiver implements.

use dom::Document;
use javascript::javascript_runtime::HostValue;
use webapi_bindings::idl::IDLOperation;

use crate::character_data::CharacterDataBinding;
use crate::operations::DOMOperation;

pub use crate::idl::INTERFACES;

/// Whether node `index` implements the generated interface `interface`.
pub fn Implements(interface: &str, document: &Document, index: usize) -> bool {
    match interface {
        "CharacterData" => crate::node::IsCharacterData(document.Node(index).Type()),
        _ => false,
    }
}

/// Dispatch `member` of the generated interface `interface` on node `index`
/// (wrapper id `receiver`), which implements it. `None` when the interface
/// declares no such member for `operation`.
pub fn Dispatch(
    interface: &str,
    document: &Document,
    index: usize,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<DOMOperation> {
    match interface {
        "CharacterData" => {
            let mut binding = CharacterDataBinding::new(document, index, receiver);
            let result =
                crate::idl::DispatchCharacterData(&mut binding, operation, member, arguments)?;
            Some(match binding.mutation.take() {
                // An exception raised after the mutation was recorded never
                // happens for these members; apply the mutation only on
                // success.
                Some(mutation) if result.exception.is_none() => DOMOperation::Mutate {
                    mutation,
                    result,
                    trace: true,
                    catch_dom_exception: false,
                },
                _ => DOMOperation::Done(result),
            })
        }
        _ => None,
    }
}
