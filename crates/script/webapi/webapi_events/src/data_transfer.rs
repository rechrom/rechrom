//! InputEvent's nullable DataTransfer IDL projection (Blink core/clipboard
//! and core/events/input_event.cc) in the Window's wrapper store: the
//! DataTransfer, DataTransferItemList, DataTransferItem, FileList,
//! InputDeviceCapabilities and the InputEvent view wrappers. All clipboard
//! state and string normalization remain on the original native
//! DataTransfer owner; bindings retain the original collection / item /
//! File owners (Chromium data_transfer_item_list.cc:36-99,
//! data_transfer_item.cc:47-110, file_list.cc:33-58).

use dom::DOM;
use interaction::script::{ScriptNativeObject, Value};
use interaction::clipboard::DragImageResource;
use interaction::clipboard::{DataTransferItem, DataTransferItemList, DataTransferItemListError};
use interaction::events::EventTargetRef;
use interaction::events::DataTransferRef;
use interaction::events::{AbstractViewRef, InputDeviceCapabilitiesRef};
use interaction::fileapi::{File, FileList};
use javascript::javascript_runtime::{
    HostContinuation, HostObjectRef, HostObjectTraceChange as C, HostResult, HostValue,
    JavaScriptExceptionKind, JavaScriptHostRuntime, JavaScriptNull,
};
use std::any::Any;
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use webapi_bindings::wrapper_store::NativeObjectStore;

/// The Window's wrapper store as the DataTransfer bindings borrow it.
/// Foreign binding cells are the store's own (`NativeObjectStore`); script
/// values are the Window's (`window_invocation::WindowScriptValues`).
pub trait DataTransferStore:
    NativeObjectStore<Native = dyn ScriptNativeObject> + crate::window_invocation::WindowScriptValues
{
    /// This store, weakly (tasks outlive the call).
    fn WeakSelf(&self) -> Weak<Self>
    where
        Self: Sized;
    /// The script value of a File (the fetch area's File wrapper, one per
    /// File value).
    fn FileValue(&self, file: Arc<File>) -> HostValue;
    /// The File a script value wraps (V8File::ToWrappable).
    fn FileFromValue(&self, value: &HostValue) -> Option<Arc<File>>;
    /// The File object of a canonical File value (traced members).
    fn FileObject(&self, file: Arc<File>) -> Rc<dyn ScriptNativeObject>;
    /// Post a task on the Window's task runner; false when none is bound.
    fn PostTask(&self, task: Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool;
}

/// The native object of a DataTransfer wrapper.
pub struct NativeInputDataTransfer {
    transfer: DataTransferRef,
    types: RefCell<Option<Value>>,
}
impl ScriptNativeObject for NativeInputDataTransfer {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.transfer) as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "DataTransfer"
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        if let Some(types) = self.types.borrow().clone() {
            visit(types);
        }
    }
}

struct NativeInputCapabilities(InputDeviceCapabilitiesRef);
struct NativeInputView {
    view: AbstractViewRef,
    script: Value,
}
impl ScriptNativeObject for NativeInputView {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.view) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "InputEventView"
    }
    fn VisitScriptValues(&self, visit: &mut dyn FnMut(Value)) {
        visit(self.script.clone());
    }
}
impl ScriptNativeObject for NativeInputCapabilities {
    fn AsAny(&self) -> &dyn Any {
        self
    }
    fn ScriptIdentity(&self) -> usize {
        Rc::as_ptr(&self.0) as *const () as usize
    }
    fn ScriptInterfaceName(&self) -> &'static str {
        "InputDeviceCapabilities"
    }
}

struct NativeInputDataTransferList(Rc<DataTransferItemList>);
struct NativeInputDataTransferItem(Rc<DataTransferItem>);
struct NativeInputFileList(Rc<FileList>);
macro_rules! native_input_wrapper {
    ($wrapper:ident, $name:literal) => {
        impl ScriptNativeObject for $wrapper {
            fn AsAny(&self) -> &dyn Any {
                self
            }
            fn ScriptIdentity(&self) -> usize {
                Rc::as_ptr(&self.0) as usize
            }
            fn ScriptInterfaceName(&self) -> &'static str {
                $name
            }
        }
    };
}
native_input_wrapper!(NativeInputDataTransferList, "DataTransferItemList");
native_input_wrapper!(NativeInputDataTransferItem, "DataTransferItem");
native_input_wrapper!(NativeInputFileList, "FileList");

fn InvalidInputDataTransfer() -> HostResult {
    HostResult::Failure(
        JavaScriptExceptionKind::kTypeError,
        "Illegal DataTransfer invocation",
    )
}

/// The native `T` a script value wraps, through this namespace's wrappers
/// or a retained cross-namespace reference.
fn NativeFromValue<T: Any>(store: &impl DataTransferStore, value: &HostValue) -> Option<Rc<T>> {
    match value {
        HostValue::Object(value) => {
            let native: Rc<dyn Any> = store.ScriptObject(value.id)?;
            native.downcast().ok()
        }
        HostValue::Retained(..) => webapi_bindings::native_reference::RetainedNativeOwner::<T>(value),
        _ => None,
    }
}

fn Receiver(id: u64) -> HostValue {
    HostValue::Object(HostObjectRef { id })
}

/// The DataTransfer bindings, for every Window store.
pub trait WindowDataTransfer: DataTransferStore + Sized {
    fn BindInputView(&self, view: AbstractViewRef, script: HostValue) -> HostValue {
        let native = Rc::new(NativeInputView {
            view,
            script: self.ScriptValue(script),
        });
        let id = self.EnsureObject(native);
        let native = self
            .ScriptObject(id)
            .expect("canonical native Window projection");
        self.Trace(native);
        self.NativeValue(id)
    }

    fn InputViewFromValue(&self, value: &HostValue) -> Option<AbstractViewRef> {
        NativeFromValue::<NativeInputView>(self, value).map(|native| native.view.clone())
    }

    fn InputViewValue(&self, event: u64, view: &AbstractViewRef) -> Option<HostValue> {
        let identity = Rc::as_ptr(view) as *const () as usize;
        let id = self.WrapperId(identity)?;
        let native = NativeFromValue::<NativeInputView>(self, &Receiver(id))?;
        self.Publish(vec![C::Reference {
            owner: event,
            slot: u64::MAX - 10,
            target: Some(id),
        }]);
        Some(self.HostValueOf(&native.script))
    }

    fn InputTransferNative(&self, transfer: DataTransferRef) -> Rc<NativeInputDataTransfer> {
        let identity = Rc::as_ptr(&transfer) as usize;
        if let Some(id) = self.WrapperId(identity) {
            if let Some(native) = NativeFromValue(self, &Receiver(id)) {
                return native;
            }
        }
        Rc::new(NativeInputDataTransfer {
            transfer,
            types: Default::default(),
        })
    }

    fn InputNativeValue(&self, object: Rc<dyn ScriptNativeObject>) -> HostValue {
        let id = self.EnsureObject(object.clone());
        self.Trace(object);
        self.NativeValue(id)
    }

    fn RememberInputForeign(&self, v: &HostValue, identity: usize) -> Option<()> {
        if let HostValue::Retained(..) = v {
            let reference = webapi_bindings::native_reference::RetainedNativeReference(v)?;
            self.RememberForeignBinding(identity, reference.BindingCell().Downgrade()?);
        }
        Some(())
    }

    fn InputCapabilitiesFromValue(&self, v: &HostValue) -> Option<InputDeviceCapabilitiesRef> {
        let native = NativeFromValue::<NativeInputCapabilities>(self, v)?;
        self.RememberInputForeign(v, native.ScriptIdentity())?;
        Some(native.0.clone())
    }

    fn InputCapabilitiesValue(
        &self,
        event: u64,
        capabilities: InputDeviceCapabilitiesRef,
    ) -> HostValue {
        self.InputMemberValue(
            event,
            u64::MAX - 8,
            Rc::new(NativeInputCapabilities(capabilities)),
        )
    }

    fn InputDataTransferFromValue(&self, value: &HostValue) -> Option<DataTransferRef> {
        let native = NativeFromValue::<NativeInputDataTransfer>(self, value)?;
        self.RememberInputForeign(value, native.ScriptIdentity())?;
        Some(native.transfer.clone())
    }

    fn InputDataTransferValue(&self, event: u64, transfer: DataTransferRef) -> HostValue {
        self.InputMemberValue(event, u64::MAX - 7, self.InputTransferNative(transfer))
    }

    fn InputMemberValue(
        &self,
        event: u64,
        slot: u64,
        native: Rc<dyn ScriptNativeObject>,
    ) -> HostValue {
        if let Some(foreign) = self.ForeignBinding(native.ScriptIdentity()) {
            let value = foreign
                .Upgrade()
                .expect("InputEvent retains native binding cell");
            self.Publish(vec![C::ValueReference {
                owner: event,
                slot,
                value: Some(value.clone()),
            }]);
            return HostValue::JavaScriptValue(value);
        }
        let id = self.EnsureObject(native.clone());
        self.Trace(native);
        // InputEvent::Trace visits data_transfer_. A keyed Member edge survives
        // updates of Event's separate dispatch-path ReferenceList.
        self.Publish(vec![C::Reference {
            owner: event,
            slot,
            target: Some(id),
        }]);
        self.NativeValue(id)
    }

    /// The native children a DataTransfer-family wrapper traces (its
    /// FileList, its DataTransfer, an item's File).
    fn InputDataTransferNativeObjects(
        &self,
        object: &Rc<dyn ScriptNativeObject>,
        natives: &mut Vec<Rc<dyn ScriptNativeObject>>,
    ) {
        if let Some(transfer) = object.AsAny().downcast_ref::<NativeInputDataTransfer>() {
            natives.push(Rc::new(NativeInputFileList(
                transfer.transfer.FileListForTracing(),
            )));
        } else if let Some(list) = object.AsAny().downcast_ref::<NativeInputDataTransferList>() {
            natives.push(self.InputTransferNative(list.0.GetDataTransfer()));
        } else if let Some(item) = object.AsAny().downcast_ref::<NativeInputDataTransferItem>() {
            natives.push(self.InputTransferNative(item.0.GetDataTransfer()));
            if let Some(file) = item.0.GetDataObjectItem().GetAsFile() {
                natives.push(self.FileObject(file));
            }
        } else if let Some(list) = object.AsAny().downcast_ref::<crate::touch::NativeTouchList>() {
            // TouchList::Trace visits values_.
            let values = list.0.borrow();
            for index in 0..values.length() {
                natives.push(Rc::new(crate::touch::NativeTouch(values.item(index))));
            }
        } else if let Some(list) = object.AsAny().downcast_ref::<NativeInputFileList>() {
            for i in 0..list.0.length() {
                if let Some(file) = list.0.item(i) {
                    natives.push(self.FileObject(file));
                }
            }
        }
    }

    fn IsInputIndexedObject(&self, receiver: u64) -> bool {
        self.ScriptObject(receiver).is_some_and(|native| {
            native.AsAny().is::<NativeInputFileList>()
                || native.AsAny().is::<NativeInputDataTransferList>()
                || native.AsAny().is::<crate::touch::NativeTouchList>()
        })
    }

    /// The wrapper of a Touch (one per Touch owner, `touch`).
    fn InputTouchValue(&self, touch: interaction::events::TouchRef) -> HostValue {
        self.InputNativeValue(Rc::new(crate::touch::NativeTouch(touch)))
    }
    /// The Touch a script value wraps (V8Touch::ToWrappable).
    fn InputTouchFromValue(&self, value: &HostValue) -> Option<interaction::events::TouchRef> {
        NativeFromValue::<crate::touch::NativeTouch>(self, value).map(|native| native.0.clone())
    }
    /// The wrapper of a TouchEvent's TouchList, traced from Event wrapper
    /// `event` at `slot` (TouchEvent::Trace visits touches_,
    /// target_touches_ and changed_touches_).
    fn InputTouchListValue(
        &self,
        event: u64,
        slot: u64,
        list: interaction::events::TouchListRef,
    ) -> HostValue {
        self.InputMemberValue(event, slot, Rc::new(crate::touch::NativeTouchList(list)))
    }

    fn InputTransferItemsValue(&self, list: Rc<DataTransferItemList>) -> HostValue {
        self.InputNativeValue(Rc::new(NativeInputDataTransferList(list)))
    }
    fn InputTransferFilesValue(&self, list: Rc<FileList>) -> HostValue {
        self.InputNativeValue(Rc::new(NativeInputFileList(list)))
    }
    /// The FileList a script FileList value wraps (one wrapper per FileList
    /// owner, so HTMLInputElement.files returns the same object while its
    /// FileList is unchanged); None for any other value.
    fn InputFileListFromValue(&self, value: &HostValue) -> Option<Rc<FileList>> {
        NativeFromValue::<NativeInputFileList>(self, value).map(|native| native.0.clone())
    }
    fn InputItemValue(&self, item: Option<Rc<DataTransferItem>>) -> HostValue {
        item.map_or(HostValue::Null(JavaScriptNull), |item| {
            self.InputNativeValue(Rc::new(NativeInputDataTransferItem(item)))
        })
    }
    /// The File object of a FileList / DataTransferItem File value (the
    /// fetch area's File wrapper, one per File value).
    fn InputFileValue(&self, file: Option<Arc<File>>) -> HostResult {
        HostResult {
            value: file.map_or(HostValue::Null(JavaScriptNull), |file| self.FileValue(file)),
            ..Default::default()
        }
    }

    /// The `__inputDataTransfer*` host members of the bootstrap's
    /// DataTransfer, InputDeviceCapabilities, DataTransferItemList,
    /// DataTransferItem and FileList classes.
    fn InvokeInputDataTransfer(
        &self,
        receiver: u64,
        member: &str,
        args: &[HostValue],
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let _ = runtime;
        let invalid = InvalidInputDataTransfer;
        let result = |value| HostResult {
            value,
            ..Default::default()
        };
        if member == "__inputDataTransferCreate" && receiver == 0 {
            // data_transfer.cc:281-287: constructor creates writable copy/paste
            // data with dropEffect/effectAllowed equal to "none".
            let native = self.InputTransferNative(
                interaction::clipboard::DataTransfer::Create(),
            );
            let id = self.EnsureObject(native.clone());
            self.Trace(native);
            return result(self.NativeValue(id));
        }
        if member == "__inputDataTransferCapabilitiesCreate" && receiver == 0 {
            let capabilities = interaction::events::InputDeviceCapabilities::Create(matches!(args.first(), Some(HostValue::Boolean(true))));
            return result(self.InputNativeValue(Rc::new(NativeInputCapabilities(capabilities))));
        }
        if let Some(capabilities) =
            NativeFromValue::<NativeInputCapabilities>(self, &Receiver(receiver))
        {
            return match member {
                "__inputDataTransferCapabilitiesBrand" => result(HostValue::Boolean(true)),
                "__inputDataTransferCapabilitiesTouch" => {
                    result(HostValue::Boolean(capabilities.0.firesTouchEvents()))
                }
                _ => invalid(),
            };
        }
        if let Some(result) = self.InvokeInputTransferItems(receiver, member, args) {
            return result;
        }
        let Some(native) = NativeFromValue::<NativeInputDataTransfer>(self, &Receiver(receiver))
        else {
            return invalid();
        };
        let transfer = &native.transfer;
        let text = |n| match args.get(n) {
            Some(HostValue::String(value)) => Some(value.as_str()),
            _ => None,
        };
        match member {
            "__inputDataTransferBrand" => result(HostValue::Boolean(true)),
            "__inputDataTransferTypesCached" => {
                if transfer.hasDataStoreItemListChanged() {
                    return HostResult::default();
                }
                result(
                    native
                        .types
                        .borrow()
                        .as_ref()
                        .map(|types| self.HostValueOf(types))
                        .unwrap_or_default(),
                )
            }
            "__inputDataTransferTypesRemember" => {
                let Some(types) = args.first() else {
                    return invalid();
                };
                *native.types.borrow_mut() = Some(self.ScriptValue(types.clone()));
                self.Trace(native);
                result(types.clone())
            }
            "__inputDataTransferGetData" => {
                let Some(kind) = text(0) else {
                    return invalid();
                };
                let value = transfer.getData(kind);
                let units = (0..value.length())
                    .map(|index| value.CodeUnitAt(index))
                    .collect::<Vec<_>>();
                result(HostValue::String16(units.into()))
            }
            "__inputDataTransferSetData" => {
                let Some(kind) = text(0) else {
                    return invalid();
                };
                match args.get(1) {
                    Some(HostValue::String(value)) => transfer.setData(kind, value),
                    Some(HostValue::String16(value)) => transfer.setDataUTF16(kind, value),
                    _ => return invalid(),
                }
                HostResult::default()
            }
            "__inputDataTransferClearData" => {
                if !args.is_empty() && text(0).is_none() {
                    return invalid();
                }
                transfer.clearData(text(0));
                HostResult::default()
            }
            "__inputDataTransferAttribute" => match text(0) {
                Some("dropEffect") => result(HostValue::String(transfer.dropEffect().into())),
                Some("effectAllowed") => result(HostValue::String(transfer.effectAllowed())),
                Some("types") => {
                    let types = transfer.types();
                    let mut values = vec![("length".into(), HostValue::Number(types.len() as f64))];
                    values.extend(
                        types
                            .into_iter()
                            .enumerate()
                            .map(|(i, value)| (i.to_string(), HostValue::String(value))),
                    );
                    result(HostValue::Record(values))
                }
                Some("items") => result(self.InputTransferItemsValue(transfer.items())),
                Some("files") => result(self.InputTransferFilesValue(transfer.files())),
                _ => invalid(),
            },
            "__inputDataTransferSetAttribute" => {
                let Some(value) = text(1) else {
                    return invalid();
                };
                match text(0) {
                    Some("dropEffect") => transfer.setDropEffect(value),
                    Some("effectAllowed") => transfer.setEffectAllowed(value),
                    _ => return invalid(),
                }
                HostResult::default()
            }
            _ => invalid(),
        }
    }

    fn InvokeInputTransferItems(
        &self,
        receiver: u64,
        member: &str,
        args: &[HostValue],
    ) -> Option<HostResult> {
        let object = Receiver(receiver);
        let result = |value| HostResult {
            value,
            ..Default::default()
        };
        let index = || match args.first() {
            Some(HostValue::Number(n)) => Some(*n as u32),
            _ => None,
        };
        // TouchList's indexed getter (touch_list.h item()): no property past
        // the end.
        if let Some(list) = NativeFromValue::<crate::touch::NativeTouchList>(self, &object) {
            if member != "__inputDataTransferIndexedItem" {
                return Some(InvalidInputDataTransfer());
            }
            let Some(index) = index() else {
                return Some(InvalidInputDataTransfer());
            };
            let touch = {
                let values = list.0.borrow();
                ((index as usize) < values.length()).then(|| values.item(index as usize))
            };
            return Some(match touch {
                Some(touch) => result(self.InputTouchValue(touch)),
                None => HostResult::default(),
            });
        }
        if let Some(list) = NativeFromValue::<NativeInputFileList>(self, &object) {
            return Some(match member {
                "__inputDataTransferListLength" => {
                    result(HostValue::Number(list.0.length() as f64))
                }
                "__inputDataTransferIndexedItem" | "__inputDataTransferFileListItem" => {
                    let Some(index) = index() else {
                        return Some(InvalidInputDataTransfer());
                    };
                    let file = list.0.item(index);
                    if file.is_none() && member == "__inputDataTransferIndexedItem" {
                        return Some(HostResult::default());
                    }
                    self.InputFileValue(file)
                }
                _ => InvalidInputDataTransfer(),
            });
        }
        if let Some(list) = NativeFromValue::<NativeInputDataTransferList>(self, &object) {
            let changed = match member {
                "__inputDataTransferListBrand" => return Some(result(HostValue::Boolean(true))),
                "__inputDataTransferListLength" => {
                    return Some(result(HostValue::Number(list.0.length() as f64)))
                }
                "__inputDataTransferIndexedItem" | "__inputDataTransferListItem" => {
                    let Some(index) = index() else {
                        return Some(InvalidInputDataTransfer());
                    };
                    let item = list.0.item(index);
                    if item.is_none() && member == "__inputDataTransferIndexedItem" {
                        return Some(HostResult::default());
                    }
                    return Some(result(self.InputItemValue(item)));
                }
                "__inputDataTransferListAdd" => {
                    let Some(HostValue::String(kind)) = args.get(1) else {
                        return Some(InvalidInputDataTransfer());
                    };
                    let data = match args.first() {
                        Some(HostValue::String(value)) => value.encode_utf16().collect::<Vec<_>>(),
                        Some(HostValue::String16(value)) => value.to_vec(),
                        _ => return Some(InvalidInputDataTransfer()),
                    };
                    list.0.addUTF16(&data, kind)
                }
                "__inputDataTransferListAddFile" => {
                    let Some(file) = args.first().and_then(|v| self.FileFromValue(v)) else {
                        return Some(InvalidInputDataTransfer());
                    };
                    Ok(list.0.addFile(file))
                }
                "__inputDataTransferListRemove" => {
                    let Some(index) = index() else {
                        return Some(InvalidInputDataTransfer());
                    };
                    list.0.deleteItem(index).map(|_| None)
                }
                "__inputDataTransferListClear" => {
                    list.0.clear();
                    Ok(None)
                }
                _ => return Some(InvalidInputDataTransfer()),
            };
            self.Trace(list);
            return Some(match changed {
                Ok(item)
                    if matches!(
                        member,
                        "__inputDataTransferListAdd" | "__inputDataTransferListAddFile"
                    ) =>
                {
                    result(self.InputItemValue(item))
                }
                Ok(_) => HostResult::default(),
                Err(DataTransferItemListError::InvalidState) => HostResult {
                    thrown: Some(self.Exception("InvalidStateError", "The list is not writable.")),
                    ..Default::default()
                },
                Err(DataTransferItemListError::NotSupported(kind)) => HostResult {
                    thrown: Some(self.Exception(
                        "NotSupportedError",
                        &format!("An item already exists for type '{kind}'."),
                    )),
                    ..Default::default()
                },
            });
        }
        let item = NativeFromValue::<NativeInputDataTransferItem>(self, &object)?;
        Some(match member {
            "__inputDataTransferItemKind" => result(HostValue::String(item.0.kind().into())),
            "__inputDataTransferItemType" => result(HostValue::String(item.0.type_().into())),
            "__inputDataTransferItemFile" => self.InputFileValue(item.0.getAsFile()),
            "__inputDataTransferItemString" => {
                if matches!(
                    args.first(),
                    None | Some(HostValue::Null(_)) | Some(HostValue::Undefined(_))
                ) {
                    return Some(HostResult::default());
                }
                let Some(HostValue::JavaScriptFunction(callback)) = args.first() else {
                    return Some(InvalidInputDataTransfer());
                };
                let Some(text) = item.0.GetAsStringForTask() else {
                    return Some(HostResult::default());
                };
                let text = HostValue::String16(
                    (0..text.length())
                        .map(|i| text.CodeUnitAt(i))
                        .collect::<Vec<_>>()
                        .into(),
                );
                let callback = callback.clone();
                let owner = self.WeakSelf();
                let posted = self.PostTask(Box::new(move |runtime| {
                    if owner.upgrade().is_none_or(|owner| owner.IsContextDestroyed()) {
                        return;
                    }
                    let called = runtime.CallValue(
                        &HostValue::JavaScriptFunction(callback),
                        &HostValue::Null(JavaScriptNull),
                        &[text],
                    );
                    if let Some(error) = called.thrown {
                        runtime.ReportException(&error);
                    }
                }));
                if !posted {
                    return Some(HostResult::Failure(
                        JavaScriptExceptionKind::kRuntimeError,
                        "DataTransferItem callback task runner is unavailable",
                    ));
                }
                HostResult::default()
            }
            _ => InvalidInputDataTransfer(),
        })
    }
}

impl<S: DataTransferStore> WindowDataTransfer for S {}

/// A FileList or DataTransferItemList's indexed property read on wrapper
/// `receiver`, prepared as a continuation.
pub fn PrepareInputIndexedGet<S: WindowDataTransfer>(
    store: &Rc<S>,
    receiver: u64,
    member: &str,
) -> Option<HostContinuation> {
    if !store.IsInputIndexedObject(receiver) {
        return None;
    }
    let Some(index) = member
        .parse::<u32>()
        .ok()
        .filter(|index| *index != u32::MAX && index.to_string() == member)
    else {
        // Not an array index: the ordinary lookup finds the generated
        // prototype members.
        return Some(Box::new(|_| webapi_bindings::host_result::unhandled()));
    };
    let owner = store.clone();
    Some(Box::new(move |runtime| {
        owner.InvokeInputDataTransfer(
            receiver,
            "__inputDataTransferIndexedItem",
            &[HostValue::Number(index as f64)],
            runtime,
        )
    }))
}

/// The Page services DataTransfer.setDragImage reads.
pub struct DragImageServices<'a> {
    pub document: &'a Rc<RefCell<DOM>>,
    /// The original Frame's CSS-to-physical LayoutZoomFactor.
    pub read_layout_zoom: Option<&'a dyn Fn() -> f32>,
    /// Retain the same CachedImage resource.
    pub retain_drag_image: Option<
        &'a dyn Fn(Rc<dom::persistent_document::DOMImageResourceContent>) -> Rc<dyn DragImageResource>,
    >,
    /// The original Document's dispatch target of a node wrapper id.
    pub resolve_event_target: Option<&'a dyn Fn(u64) -> Option<EventTargetRef>>,
    /// Publish a trace-graph change.
    pub publish: &'a dyn Fn(C),
}

/// DataTransfer.setDragImage (a host member of the generated
/// DataTransfer) on wrapper `receiver` of `store`: [`SetDragImage`] on its
/// DataTransfer.
pub fn SetDragImageOn<S: WindowDataTransfer>(
    store: &S,
    services: &DragImageServices<'_>,
    receiver: u64,
    arguments: &[HostValue],
) -> HostResult {
    let Some(transfer) =
        store.InputDataTransferFromValue(&HostValue::Object(javascript::javascript_runtime::HostObjectRef { id: receiver }))
    else {
        return webapi_bindings::host_result::type_error("Illegal DataTransfer invocation");
    };
    SetDragImage(services, &transfer, receiver, arguments)
}

/// DataTransfer.setDragImage(image, x, y) (data_transfer.cc:408-426) on
/// `transfer`, the DataTransfer of wrapper `receiver`. Copy/paste
/// DataTransfer ignores drag images. HTMLImageElement::CachedImage reads
/// its resident ImageLoader rather than a LayoutImage, which a detached
/// image does not have.
pub fn SetDragImage(
    services: &DragImageServices<'_>,
    transfer: &DataTransferRef,
    receiver: u64,
    arguments: &[HostValue],
) -> HostResult {
    let [HostValue::Object(image), HostValue::Number(x), HostValue::Number(y)] = arguments else {
        return webapi_bindings::host_result::type_error(
            "DataTransfer drag image requires an Element and coordinates",
        );
    };
    let (is_element, detached_image) = {
        let document = services.document.borrow();
        let document = document.GetDocument();
        match document.FindNodeById(image.id) {
            Some(i) if document.Node(i).Type() == dom::persistent_document::DOMNodeType::kElement => (
                true,
                (document.Node(i).IsHTMLElement("img") && !document.IsConnectedToDocument(i)).then(
                    || {
                        document
                            .ExistingHTMLImageLoader(i)
                            .and_then(|loader| loader.GetContent())
                    },
                ),
            ),
            _ => (false, None),
        }
    };
    if !is_element {
        return webapi_bindings::host_result::type_error(
            "DataTransfer drag image requires an Element",
        );
    }
    if transfer.IsForDragAndDrop() && transfer.CanWriteData() {
        let Some(zoom) = services.read_layout_zoom.map(|read| read()) else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "DataTransfer image Frame zoom is unavailable",
            );
        };
        let location = gfx::ScaleToRoundedPointUniform(
            gfx::Point::new(*x as i32, *y as i32),
            zoom,
        );
        let location = (location.x(), location.y());
        if let Some(content) = detached_image {
            let resource = match content {
                Some(content) => {
                    let Some(retain) = services.retain_drag_image else {
                        return HostResult::Failure(
                            JavaScriptExceptionKind::kRuntimeError,
                            "DataTransfer image resource producer is unavailable",
                        );
                    };
                    Some(retain(content))
                }
                None => None,
            };
            if let Some(resource) = resource {
                transfer.SetDragImageResource(resource, location);
            } else {
                transfer.ClearDragImage();
            }
            (services.publish)(C::Reference {
                owner: receiver,
                slot: u64::MAX - 9,
                target: None,
            });
            return HostResult::default();
        }
        let Some(target) = services
            .resolve_event_target
            .and_then(|resolve| resolve(image.id))
        else {
            return HostResult::Failure(
                JavaScriptExceptionKind::kRuntimeError,
                "DataTransfer drag image target is unavailable",
            );
        };
        transfer.SetDragImageElement(target, location);
        (services.publish)(C::Reference {
            owner: receiver,
            slot: u64::MAX - 9,
            target: Some(image.id),
        });
    }
    HostResult::default()
}

// ---- The generated DataTransfer family (idl/data_transfer.idl,
// data_transfer_item_list.idl, data_transfer_item.idl, file_list.idl,
// input_device_capabilities.idl) ----

use crate::idl;
use javascript::javascript_runtime::{HostCall, JavaScriptFunction};
use webapi_bindings::idl::{DOMString, IDLException, IDLOperation, IDLResult};
use webapi_bindings::wrapper_store::GeneratedCall;

/// The interfaces of the DataTransfer family.
/// Touch and TouchList (`touch`) share the family's store routing.
pub const DATA_TRANSFER_INTERFACES: [&str; 7] = [
    "DataTransfer",
    "DataTransferItemList",
    "DataTransferItem",
    "FileList",
    "InputDeviceCapabilities",
    "Touch",
    "TouchList",
];

/// The DataTransfer-family interface of wrapper `receiver`'s native object
/// (`None` for any other wrapper).
pub fn DataTransferInterfaceOf<S: DataTransferStore>(store: &S, receiver: u64) -> Option<&'static str> {
    let native = store.ScriptObject(receiver)?;
    let any = native.AsAny();
    if any.is::<NativeInputDataTransfer>() {
        Some("DataTransfer")
    } else if any.is::<NativeInputDataTransferList>() {
        Some("DataTransferItemList")
    } else if any.is::<NativeInputDataTransferItem>() {
        Some("DataTransferItem")
    } else if any.is::<NativeInputFileList>() {
        Some("FileList")
    } else if any.is::<NativeInputCapabilities>() {
        Some("InputDeviceCapabilities")
    } else if any.is::<crate::touch::NativeTouch>() {
        Some("Touch")
    } else if any.is::<crate::touch::NativeTouchList>() {
        Some("TouchList")
    } else {
        None
    }
}

/// The wrapper id of a store value (a wrapper of this store, possibly
/// tagged with the store's namespace) as an interface-typed IDL value.
fn ObjectRef(value: HostValue) -> IDLResult<Option<HostObjectRef>> {
    match value {
        HostValue::Object(object) => Ok(Some(object)),
        HostValue::Retained(_, inner) => ObjectRef(*inner),
        HostValue::Null(_) | HostValue::Undefined(_) => Ok(None),
        _ => Err(IDLException::NotImplemented),
    }
}

fn Units(value: foundation::String) -> DOMString {
    DOMString::Units(
        (0..value.length())
            .map(|index| value.CodeUnitAt(index))
            .collect::<Vec<_>>()
            .into(),
    )
}

/// The receiver of one generated DataTransfer-family member: wrapper
/// `receiver` of the Window store (0 for a constructor).
pub struct DataTransferBinding<'a, S: WindowDataTransfer> {
    pub store: &'a S,
    pub receiver: u64,
}

impl<S: WindowDataTransfer> DataTransferBinding<'_, S> {
    pub(crate) fn Native<T: Any>(&self) -> IDLResult<Rc<T>> {
        NativeFromValue::<T>(self.store, &Receiver(self.receiver))
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    fn Transfer(&self) -> IDLResult<DataTransferRef> {
        Ok(self.Native::<NativeInputDataTransfer>()?.transfer.clone())
    }
    fn ItemValue(&self, item: Option<Rc<DataTransferItem>>) -> IDLResult<Option<HostObjectRef>> {
        ObjectRef(self.store.InputItemValue(item))
    }
    fn FileValue(&self, file: Option<Arc<File>>) -> IDLResult<Option<HostObjectRef>> {
        ObjectRef(self.store.InputFileValue(file).value)
    }
    fn ListChanged(
        &self,
        list: Rc<NativeInputDataTransferList>,
        changed: Result<Option<Rc<DataTransferItem>>, DataTransferItemListError>,
    ) -> IDLResult<Option<Rc<DataTransferItem>>> {
        self.store.Trace(list);
        changed.map_err(|error| match error {
            DataTransferItemListError::InvalidState => {
                IDLException::DOM("InvalidStateError", "The list is not writable.")
            }
            DataTransferItemListError::NotSupported(kind) => IDLException::DOM(
                "NotSupportedError",
                format!("An item already exists for type '{kind}'."),
            ),
        })
    }
}

// cpp: third_party/blink/renderer/core/clipboard/data_transfer.cc
impl<S: WindowDataTransfer> idl::DataTransferImpl for DataTransferBinding<'_, S> {
    /// data_transfer.cc:281-287: a writable copy/paste DataTransfer whose
    /// dropEffect and effectAllowed are "none".
    fn Constructor(&mut self) -> IDLResult<HostObjectRef> {
        let native = self.store.InputTransferNative(
            interaction::clipboard::DataTransfer::Create(),
        );
        let id = self.store.EnsureObject(native.clone());
        self.store.Trace(native);
        Ok(HostObjectRef { id })
    }
    fn dropEffect(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Transfer()?.dropEffect().into()))
    }
    fn setDropEffect(&mut self, value: DOMString) -> IDLResult<()> {
        self.Transfer()?.setDropEffect(&value.ToText());
        Ok(())
    }
    fn effectAllowed(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(self.Transfer()?.effectAllowed()))
    }
    fn setEffectAllowed(&mut self, value: DOMString) -> IDLResult<()> {
        self.Transfer()?.setEffectAllowed(&value.ToText());
        Ok(())
    }
    /// [SameObject] items (data_transfer.cc:271-273).
    fn items(&self) -> IDLResult<HostObjectRef> {
        let items = self.Transfer()?.items();
        ObjectRef(self.store.InputTransferItemsValue(items))?.ok_or(IDLException::NotImplemented)
    }
    /// data_transfer.cc:315-327.
    fn getData(&mut self, format: DOMString) -> IDLResult<DOMString> {
        Ok(Units(self.Transfer()?.getData(&format.ToText())))
    }
    /// data_transfer.cc:329-334.
    fn setData(&mut self, format: DOMString, data: DOMString) -> IDLResult<()> {
        let transfer = self.Transfer()?;
        let format = format.ToText();
        match data.Units() {
            Some(units) => transfer.setDataUTF16(&format, &units),
            None => transfer.setData(&format, &data.ToText()),
        }
        Ok(())
    }
    /// data_transfer.cc:289-300.
    fn clearData(&mut self, format: Option<DOMString>) -> IDLResult<()> {
        let format = format.map(|format| format.ToText());
        self.Transfer()?.clearData(format.as_deref());
        Ok(())
    }
    /// [SameObject] files (data_transfer.cc:336-347).
    fn files(&self) -> IDLResult<HostObjectRef> {
        let files = self.Transfer()?.files();
        ObjectRef(self.store.InputTransferFilesValue(files))?.ok_or(IDLException::NotImplemented)
    }
}

// cpp: third_party/blink/renderer/core/clipboard/data_transfer_item_list.cc
impl<S: WindowDataTransfer> idl::DataTransferItemListImpl for DataTransferBinding<'_, S> {
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Native::<NativeInputDataTransferList>()?.0.length())
    }
    /// The indexed getter (data_transfer_item_list.cc:40-49); a missing
    /// index is no property.
    fn item(&mut self, index: u32) -> IDLResult<HostObjectRef> {
        let item = self.Native::<NativeInputDataTransferList>()?.0.item(index);
        self.ItemValue(item)?.ok_or(IDLException::NotImplemented)
    }
    /// data_transfer_item_list.cc:59-73.
    fn add(&mut self, data: DOMString, kind: DOMString) -> IDLResult<Option<HostObjectRef>> {
        let list = self.Native::<NativeInputDataTransferList>()?;
        let data: Vec<u16> = match data.Units() {
            Some(units) => units.to_vec(),
            None => data.ToText().encode_utf16().collect(),
        };
        let changed = list.0.addUTF16(&data, &kind.ToText());
        let item = self.ListChanged(list, changed)?;
        self.ItemValue(item)
    }
    /// data_transfer_item_list.cc:75-84.
    fn add_1(&mut self, file: HostObjectRef) -> IDLResult<Option<HostObjectRef>> {
        let list = self.Native::<NativeInputDataTransferList>()?;
        let file = self
            .store
            .FileFromValue(&HostValue::Object(file))
            .ok_or_else(|| {
                IDLException::TypeError(
                    "Failed to execute 'add' on 'DataTransferItemList': parameter 1 is not of type 'File'.".into(),
                )
            })?;
        let changed = Ok(list.0.addFile(file));
        let item = self.ListChanged(list, changed)?;
        self.ItemValue(item)
    }
    /// data_transfer_item_list.cc:51-57.
    fn deleteItem(&mut self, index: u32) -> IDLResult<()> {
        let list = self.Native::<NativeInputDataTransferList>()?;
        let changed = list.0.deleteItem(index).map(|_| None);
        self.ListChanged(list, changed).map(|_| ())
    }
    /// data_transfer_item_list.cc:86-90.
    fn clear(&mut self) -> IDLResult<()> {
        let list = self.Native::<NativeInputDataTransferList>()?;
        list.0.clear();
        self.ListChanged(list, Ok(None)).map(|_| ())
    }
}

// cpp: third_party/blink/renderer/core/clipboard/data_transfer_item.cc
impl<S: WindowDataTransfer> idl::DataTransferItemImpl for DataTransferBinding<'_, S> {
    fn kind(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            self.Native::<NativeInputDataTransferItem>()?.0.kind().into(),
        ))
    }
    fn r#type(&self) -> IDLResult<DOMString> {
        Ok(DOMString::Text(
            self.Native::<NativeInputDataTransferItem>()?.0.type_().into(),
        ))
    }
    /// data_transfer_item.cc:64-88: the callback runs in a task with the
    /// string; no callback or no string does nothing.
    fn getAsString(&mut self, callback: Option<JavaScriptFunction>) -> IDLResult<()> {
        let item = self.Native::<NativeInputDataTransferItem>()?;
        let Some(callback) = callback else {
            return Ok(());
        };
        let Some(text) = item.0.GetAsStringForTask() else {
            return Ok(());
        };
        let text = HostValue::String16(
            (0..text.length())
                .map(|i| text.CodeUnitAt(i))
                .collect::<Vec<_>>()
                .into(),
        );
        let owner = self.store.WeakSelf();
        let posted = self.store.PostTask(Box::new(move |runtime| {
            if owner.upgrade().is_none_or(|owner| owner.IsContextDestroyed()) {
                return;
            }
            let called = runtime.CallValue(
                &HostValue::JavaScriptFunction(callback),
                &HostValue::Null(JavaScriptNull),
                &[text],
            );
            if let Some(error) = called.thrown {
                runtime.ReportException(&error);
            }
        }));
        if !posted {
            return Err(IDLException::TypeError(
                "DataTransferItem callback task runner is unavailable".into(),
            ));
        }
        Ok(())
    }
    /// data_transfer_item.cc:90-99.
    fn getAsFile(&mut self) -> IDLResult<Option<HostObjectRef>> {
        let file = self.Native::<NativeInputDataTransferItem>()?.0.getAsFile();
        self.FileValue(file)
    }
}

// cpp: third_party/blink/renderer/core/fileapi/file_list.cc
impl<S: WindowDataTransfer> idl::FileListImpl for DataTransferBinding<'_, S> {
    /// file_list.cc:39-43.
    fn item(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        let file = self.Native::<NativeInputFileList>()?.0.item(index);
        self.FileValue(file)
    }
    fn length(&self) -> IDLResult<u32> {
        Ok(self.Native::<NativeInputFileList>()?.0.length())
    }
}

// cpp: third_party/blink/renderer/core/input/input_device_capabilities.cc
impl<S: WindowDataTransfer> idl::InputDeviceCapabilitiesImpl for DataTransferBinding<'_, S> {
    /// input_device_capabilities.cc:11-17.
    fn Constructor(&mut self, init: idl::InputDeviceCapabilitiesInit) -> IDLResult<HostObjectRef> {
        let capabilities = interaction::events::InputDeviceCapabilities::Create(init.firesTouchEvents);
        ObjectRef(self.store.InputNativeValue(Rc::new(NativeInputCapabilities(capabilities))))?
            .ok_or(IDLException::NotImplemented)
    }
    fn firesTouchEvents(&self) -> IDLResult<bool> {
        Ok(self.Native::<NativeInputCapabilities>()?.0.firesTouchEvents())
    }
}

/// Dispatch one generated DataTransfer-family member of `interface` on
/// wrapper `receiver` (0 for a constructor).
pub fn DispatchDataTransfer<S: WindowDataTransfer>(
    store: &S,
    interface: &str,
    receiver: u64,
    operation: IDLOperation,
    member: &str,
    arguments: &[HostValue],
) -> Option<HostResult> {
    let mut binding = DataTransferBinding { store, receiver };
    match interface {
        "DataTransfer" => idl::DispatchDataTransfer(&mut binding, operation, member, arguments),
        "DataTransferItemList" => {
            idl::DispatchDataTransferItemList(&mut binding, operation, member, arguments)
        }
        "DataTransferItem" => idl::DispatchDataTransferItem(&mut binding, operation, member, arguments),
        "FileList" => idl::DispatchFileList(&mut binding, operation, member, arguments),
        "InputDeviceCapabilities" => {
            idl::DispatchInputDeviceCapabilities(&mut binding, operation, member, arguments)
        }
        "Touch" => idl::DispatchTouch(&mut binding, operation, member, arguments),
        "TouchList" => idl::DispatchTouchList(&mut binding, operation, member, arguments),
        _ => None,
    }
}

/// DataTransfer.types ([CachedAttribute=hasDataStoreItemListChanged]
/// FrozenArray<DOMString>, data_transfer.cc:304-313): the frozen array of
/// the last read while the item list is unchanged, else a new one.
fn DataTransferTypes<S: WindowDataTransfer>(
    store: &S,
    receiver: u64,
    runtime: &mut dyn JavaScriptHostRuntime,
) -> HostResult {
    let Some(native) = NativeFromValue::<NativeInputDataTransfer>(store, &Receiver(receiver)) else {
        return InvalidInputDataTransfer();
    };
    if !native.transfer.hasDataStoreItemListChanged() {
        if let Some(types) = native.types.borrow().as_ref() {
            return HostResult {
                value: store.HostValueOf(types),
                ..Default::default()
            };
        }
    }
    let values: Vec<HostValue> = native
        .transfer
        .types()
        .into_iter()
        .map(HostValue::String)
        .collect();
    let types = runtime.CreateFrozenArray(&values);
    if types.thrown.is_some() || types.exception.is_some() {
        return types;
    }
    *native.types.borrow_mut() = Some(store.ScriptValue(types.value.clone()));
    store.Trace(native);
    types
}

/// The generated DataTransfer-family members (constructors, attributes and
/// operations of a DataTransfer, DataTransferItemList, DataTransferItem,
/// FileList or InputDeviceCapabilities wrapper of the store), prepared as
/// a continuation. `local` resolves a receiver to its wrapper id in the
/// store's namespace. DataTransfer.setDragImage stays the facade's (the
/// Page doors).
pub fn PrepareDataTransferMember<S: WindowDataTransfer + 'static>(
    store: &Rc<S>,
    call: &HostCall<'_>,
    local: &dyn Fn(&HostValue) -> Option<u64>,
) -> Option<HostContinuation> {
    let interface_of = |value: &HostValue| -> Option<(u64, &'static str)> {
        let id = local(value)?;
        Some((id, DataTransferInterfaceOf(&**store, id)?))
    };
    let (receiver, interface, operation, member, arguments): (u64, &'static str, IDLOperation, &str, Vec<HostValue>) =
        match GeneratedCall::Read(call)? {
            GeneratedCall::Construct { interface, arguments }
                if matches!(interface, "DataTransfer" | "InputDeviceCapabilities") =>
            {
                let interface = if interface == "DataTransfer" { "DataTransfer" } else { "InputDeviceCapabilities" };
                (0, interface, IDLOperation::Construct, "constructor", arguments.to_vec())
            }
            GeneratedCall::Getter { receiver, interface, member }
                if DATA_TRANSFER_INTERFACES.contains(&interface) =>
            {
                let (id, actual) = interface_of(receiver)?;
                if actual != interface {
                    return None;
                }
                if interface == "DataTransfer" && member == "types" {
                    let owner = store.clone();
                    return Some(Box::new(move |runtime| DataTransferTypes(&*owner, id, runtime)));
                }
                (id, actual, IDLOperation::Get, member, Vec::new())
            }
            GeneratedCall::Setter { receiver, interface, member, value }
                if interface == "DataTransfer" =>
            {
                let (id, actual) = interface_of(receiver)?;
                if actual != interface {
                    return None;
                }
                (id, actual, IDLOperation::Set, member, vec![value.clone()])
            }
            GeneratedCall::Operation { receiver, member, arguments } if member != "setDragImage" => {
                let (id, actual) = interface_of(receiver)?;
                (id, actual, IDLOperation::Call, member, arguments.to_vec())
            }
            _ => return None,
        };
    let owner = store.clone();
    let member = member.to_owned();
    Some(Box::new(move |_| {
        DispatchDataTransfer(&*owner, interface, receiver, operation, &member, &arguments)
            .filter(|result| result.handled)
            .unwrap_or_else(InvalidInputDataTransfer)
    }))
}
