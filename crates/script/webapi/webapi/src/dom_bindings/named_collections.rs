//! Blink V8HTMLFormElement and V8HTMLCollection indexed and named property
//! handlers. The DOM keeps live membership and per-form name state. Only
//! this table turns the result into a wrapper in the current realm.
use super::*;
use dom::persistent_document::DOMFormNamedItem;
use javascript::javascript_runtime::HostIndexedAndNamedProperties;
use webapi_dom::collection_binding;
use webapi_html::radio_node_list;

fn index(key: &str) -> Option<usize> {
    let n = key.parse::<u32>().ok()?;
    (n != u32::MAX && n.to_string() == key).then_some(n as usize)
}

impl DOMJavaScriptBindings {
    // bind_gen/interface.py:5969-6031, html_form_element.idl:42-44.
    // LegacyOverrideBuiltIns is specific to the form. The controls
    // collection declares its own named getter, without the inherited
    // HTMLCollection getter's LegacyUnenumerableNamedProperties.
    pub(super) fn CollectionHandlers(
        &self,
        id: HostObjectId,
    ) -> Option<HostIndexedAndNamedProperties> {
        let interface = if let Some(collection) = self.collections.borrow().get(&id) {
            match CollectionInterfaceName(&collection.kind) {
                name @ ("HTMLCollection" | "HTMLFormControlsCollection") => name,
                _ => return None,
            }
        } else {
            let owner = self.document.try_borrow().ok()?;
            let doc = owner.GetDocument();
            let node = doc.FindNodeById(id)?;
            if !doc.Node(node).IsHTMLElement("form") {
                return None;
            }
            "HTMLFormElement"
        };
        if !self.prototypes.contains_key(interface) {
            return None;
        }
        debug_assert!(GeneratedInterfaces()
            .SpecialOperation(interface, webapi_bindings::idl::IDLSpecial::NamedGetter)
            .is_some());
        Some(HostIndexedAndNamedProperties {
            getter: NamedPropertyCallback::Getter.Member(),
            query: NamedPropertyCallback::Query.Member(),
            enumerator: NamedPropertyCallback::Enumerator.Member(),
            override_builtins: interface == "HTMLFormElement",
            enumerable_names: interface == "HTMLFormControlsCollection",
        })
    }

    fn FormNamedGetter(&self, root: u64, name: &str, on_form: bool) -> Option<HostObjectRef> {
        let item = {
            let owner = self.document.borrow();
            let doc = owner.GetDocument();
            doc.FormNamedItem(doc.FindNodeById(root)?, name, on_form)?
        };
        Some(match item {
            DOMFormNamedItem::Element(id) => HostObjectRef { id },
            DOMFormNamedItem::RadioNodeList { only_images } => self.collection(
                root,
                if only_images {
                    "radioImgNodeList"
                } else {
                    "radioNodeList"
                },
                name,
            ),
        })
    }

    pub(super) fn FormControlsNamedItem(&self, root: u64, args: &[HostValue]) -> HostResult {
        let name = match args.first() {
            Some(HostValue::String(name)) => name.as_str(),
            Some(HostValue::String16(name)) => &String::from_utf16_lossy(name),
            _ => return Self::type_error("Expected a DOMString"),
        };
        Self::value(
            self.FormNamedGetter(root, name, false)
                .map_or(HostValue::Null(JavaScriptNull), HostValue::Object),
        )
    }

    pub(super) fn CollectionProperty(
        &self,
        id: HostObjectId,
        callback: NamedPropertyCallback,
        args: &[HostValue],
    ) -> Option<HostResult> {
        let handler = self.CollectionHandlers(id)?;
        let on_form = handler.override_builtins;
        let key = match args.first() {
            Some(HostValue::String(name)) => name.as_str(),
            _ if callback == NamedPropertyCallback::Enumerator => "",
            _ => return Some(Self::unhandled()),
        };
        let ordinal = index(key);
        let collections = self.collections.borrow();
        let item = if let Some(c) = collections.get(&id) {
            if c.kind == "formControls"
                && ordinal.is_none()
                && callback != NamedPropertyCallback::Enumerator
            {
                let root = c.root;
                drop(collections); // The getter may create a live RadioNodeList.
                self.FormNamedGetter(root, key, false)
            } else {
                let nodes = self.collection_nodes(c);
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                if callback == NamedPropertyCallback::Enumerator {
                    let mut keys: Vec<_> = (0..nodes.len())
                        .map(|n| HostValue::String(n.to_string()))
                        .collect();
                    keys.extend(
                        collection_binding::SupportedPropertyNames(document, &nodes)
                            .into_iter()
                            .filter(|name| index(name).is_none())
                            .map(HostValue::String),
                    );
                    return Some(Self::value(HostValue::Array(keys)));
                }
                match ordinal {
                    Some(n) => nodes.get(n).copied(),
                    None => collection_binding::NamedItem(document, &nodes, key),
                }
                .map(|id| HostObjectRef { id })
            }
        } else {
            drop(collections);
            debug_assert!(on_form);
            if callback == NamedPropertyCallback::Enumerator || ordinal.is_some() {
                let owner = self.document.borrow();
                let document = owner.GetDocument();
                let nodes = document.EnumerableFormControlNodeIds(document.FindNodeById(id)?);
                if callback == NamedPropertyCallback::Enumerator {
                    // [NotEnumerable] omits the named enumerator.
                    let keys = (0..nodes.len())
                        .map(|n| HostValue::String(n.to_string()))
                        .collect();
                    return Some(Self::value(HostValue::Array(keys)));
                }
                nodes.get(ordinal?).map(|&id| HostObjectRef { id })
            } else {
                self.FormNamedGetter(id, key, true)
            }
        };
        Some(match callback {
            NamedPropertyCallback::Getter => item.map_or_else(Self::unhandled, |object| {
                Self::value(HostValue::Object(object))
            }),
            NamedPropertyCallback::Query => Self::value(HostValue::Boolean(item.is_some())),
            _ => Self::unhandled(),
        })
    }

    pub(super) fn RadioListValue(&self, id: u64, write: Option<&[HostValue]>) -> HostResult {
        let mutation = {
            let table = self.collections.borrow();
            let Some(collection) = table.get(&id) else {
                return Self::type_error("Illegal invocation");
            };
            let members = self.collection_nodes(collection);
            let owner = self.document.borrow();
            let document = owner.GetDocument();
            let Some(args) = write else {
                return Self::value(HostValue::String16(radio_node_list::Value(
                    document, &members,
                )));
            };
            let units;
            let value = match args.first() {
                Some(HostValue::String(text)) => {
                    units = text.encode_utf16().collect::<Vec<_>>();
                    units.as_slice()
                }
                Some(HostValue::String16(text)) => text.as_ref(),
                _ => return Self::type_error("Expected a DOMString"),
            };
            radio_node_list::SetValue(document, &members, value)
        };
        if let Some(change) = mutation {
            (self.emit_mutation.borrow_mut())(&change);
        }
        HostResult::default()
    }
}
