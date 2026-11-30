//! Chromium FormData's binding projection beyond its generated interface
//! (`webapi_fetch::form_data`): ElementInternals' form values, the
//! FormData entry Files traced from a FormData wrapper and FormDataEvent
//! construction. The canonical entry-list and File owners are shared by
//! form construction, formdata dispatch and navigation; a File value is the
//! fetch area's Blob File object (`webapi_fetch::blob::Blob::FromFile`),
//! one wrapper per File value.
use super::*;
use interaction::dispatch::core::{
    dom::events::event::EventInit,
    events::form_data_event::FormDataEvent,
    fileapi::{file::File, form_data::EntryValue, form_data_object::FormDataObject},
};
use std::sync::Arc;
use webapi_fetch::blob::{self, Blob};

impl AbortBindings {
    pub(in crate::dom_bindings) fn ElementInternalsStateValue(
        &self,
        value: dom::element_internals::ElementInternalsValue,
    ) -> HostValue {
        use dom::element_internals::ElementInternalsValue as V;
        match value {
            V::String(value) => HostValue::String(value),
            V::File(file) => self.FormValue(EntryValue::File(file)),
            V::FormData(data) => {
                let data = FormDataObject::new(Rc::unwrap_or_clone(data));
                let id = self.EnsureObject(data.clone());
                self.Trace(data);
                self.NativeValue(id)
            }
        }
    }
    pub(in crate::dom_bindings) fn ElementInternalsValue(
        &self,
        value: &HostValue,
    ) -> Option<Option<dom::element_internals::ElementInternalsValue>> {
        use dom::element_internals::ElementInternalsValue as V;
        match value {
            HostValue::Null(_) => Some(None),
            HostValue::String(text) => Some(Some(V::String(text.clone()))),
            HostValue::String16(text) => Some(Some(V::String(String::from_utf16_lossy(text)))),
            value => self
                .InputFileFromValue(value)
                .map(|file| Some(V::File(file)))
                .or_else(|| {
                    self.NativeFromValue::<FormDataObject>(value)
                        .map(|data| Some(V::FormData(Rc::new(data.Read(Clone::clone)))))
                }),
        }
    }
    pub(in crate::dom_bindings) fn BindFormDataConstructor(
        &self,
        constructor: Option<super::super::services::FormDataConstructor>,
    ) {
        *self.form_data_constructor.borrow_mut() = constructor;
    }
    /// The File object of a canonical File value (FormData::Entry::Trace
    /// and the DataTransfer / FileList items trace their File members).
    pub(super) fn FileObject(&self, file: Arc<File>) -> Rc<dyn ScriptNativeObject> {
        Blob::FromFile(file)
    }
    pub(super) fn FormDataNativeObjects(
        &self,
        object: &Rc<dyn ScriptNativeObject>,
        natives: &mut Vec<Rc<dyn ScriptNativeObject>>,
    ) {
        if let Some(data) = object.AsAny().downcast_ref::<FormDataObject>() {
            data.Read(|data| {
                for entry in data.Entries() {
                    if let EntryValue::File(file) = &entry.value {
                        natives.push(self.FileObject(file.clone()));
                    }
                }
            });
        }
    }
    /// The script value of an entry value: its string, or its File's
    /// wrapper.
    pub(super) fn FormValue(&self, entry: EntryValue) -> HostValue {
        webapi_fetch::form_data::EntryScriptValue(self, entry)
    }
    /// The File a script value wraps (V8File::ToWrappable).
    pub(super) fn InputFileFromValue(&self, value: &HostValue) -> Option<Arc<File>> {
        blob::FromValue(self, value)
            .filter(|blob| blob.IsFile())
            .map(|blob| blob.Data().clone())
    }
    pub(super) fn InvokeFormData(
        &self,
        receiver: u64,
        member: &str,
        args: &[HostValue],
        _runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let invalid = || {
            HostResult::Failure(
                JavaScriptExceptionKind::kTypeError,
                "Illegal FormData invocation",
            )
        };
        let result = |value| HostResult {
            value,
            ..Default::default()
        };
        let text = |n: usize| match args.get(n) {
            Some(HostValue::String(text)) => text.clone(),
            Some(HostValue::String16(text)) => String::from_utf16_lossy(text),
            _ => String::new(),
        };
        if member == "__formDataEventCreate" && receiver == 0 {
            let Some(data) = args
                .get(1)
                .and_then(|v| self.NativeFromValue::<FormDataObject>(v))
            else {
                return HostResult::Failure(
                    JavaScriptExceptionKind::kTypeError,
                    "Failed to construct 'FormDataEvent': member formData is not of type FormData.",
                );
            };
            let Some(clock) = self.clock.as_ref() else {
                return invalid();
            };
            let b = |n| matches!(args.get(n), Some(HostValue::Boolean(true)));
            let event = EventRef::new(FormDataEvent::WithType(
                &text(0),
                EventInit {
                    bubbles: b(2),
                    cancelable: b(3),
                    composed: b(4),
                },
                data.clone(),
                clock.as_ref(),
            ));
            let id = self
                .events
                .borrow_mut()
                .BindConstructedNative(&event, || self.Allocate());
            let data_id = self.EnsureObject(data.clone());
            self.Trace(data);
            self.Publish([C::Reference {
                owner: id,
                slot: 0,
                target: Some(data_id),
            }]);
            return result(self.NativeValue(id));
        }
        if member == "__formDataEventData" {
            let event = self.events.borrow().NativeEvent(receiver);
            let data = event.and_then(|event| {
                event
                    .borrow()
                    .AsFormDataEvent()
                    .map(|event| event.formData())
            });
            let Some(data) = data else {
                return invalid();
            };
            let id = self.EnsureObject(data.clone());
            self.Trace(data);
            self.Publish([C::Reference {
                owner: receiver,
                slot: 0,
                target: Some(id),
            }]);
            return result(self.NativeValue(id));
        }
        invalid()
    }
}
