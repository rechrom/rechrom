//! LocalWindowProxy::GetNamedProperty (local_window_proxy.cc:580-603).
//! The Document's named own properties are separate from WindowProperties.
use super::*;

pub(super) const GET_NAMED_PROPERTY: &str = "__documentNamedProperty";

impl DOMJavaScriptBindings {
    pub(super) fn PrepareDocumentNamedProperty(
        &self,
        root: HostObjectId,
        args: &[HostValue],
    ) -> HostContinuation {
        let [HostValue::String(key)] = args else {
            return Box::new(|_| Self::unhandled());
        };
        let item = {
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            if root != document.Node(document.Root()).Id() || !document.HasNamedItem(key) {
                return Box::new(|_| Self::unhandled());
            }
            let collection = self.collection(root, "documentNamedItems", key);
            let table = self.collections.borrow();
            let Some(items) = table.get(&collection.id) else {
                return Box::new(|_| Self::unhandled());
            };
            let nodes = self.collection_nodes(items);
            match &*nodes {
                [] => return Box::new(|_| Self::unhandled()),
                &[id] => HostObjectRef { id },
                _ => return Box::new(move |_| Self::value(HostValue::Object(collection))),
            }
        };
        let iframe = self.node(item.id).is_some_and(|index| {
            self.document
                .borrow()
                .GetDocument()
                .Node(index)
                .IsHTMLElement("iframe")
        });
        let frame = iframe.then(|| self.PrepareFrameOwnerContentGetter(item.id, "contentWindow"));
        // Child initialization may reenter script. Run after dropping the
        // document and collection borrows. An unframed iframe is the element.
        Box::new(move |runtime| {
            if let Some(get) = frame {
                let answer = get(runtime);
                if !matches!(answer.value, HostValue::Null(_)) {
                    return answer;
                }
            }
            Self::value(HostValue::Object(item))
        })
    }
}
