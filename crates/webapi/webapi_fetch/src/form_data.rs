//! FormData behind its generated `FormDataImpl` (idl/form_data.idl).
//! Chromium core/html/forms/form_data.cc:150-259,354-398.
//!
//! The entry list is the canonical `fileapi::form_data::FormData` inside
//! interaction's `FormDataObject`, shared with form construction, the
//! formdata event and form submission. Its File values are the File API
//! value root's `fileapi::File`, projected as this area's [`Blob`] File
//! objects (one wrapper per File value).
//!
//! The constructor is a host member: FormData::Create(form, submitter)
//! constructs the entry list of an HTMLFormElement through the facade's
//! form construction door, which this area cannot
//! reach. FormData lives here, beside Blob and URLSearchParams, because the
//! BodyInit / XMLHttpRequestBodyInit unions brand-test it in this model and
//! request / XMLHttpRequest body extraction reads its entries.
//!
//! Routed through `body_bindings::DispatchBody`; the facade answers the
//! constructor after checking the form and submitter brands.

use crate::blob::{self, Blob};
use crate::idl::FormDataImpl;
use crate::wrapper_store::FetchBindingsHost;
use interaction::dispatch::core::fileapi::{
    file::File,
    form_data::EntryValue,
    form_data_object::FormDataObject,
};
use javascript::javascript_runtime::{HostObjectRef, HostValue, JavaScriptNull};
use std::{any::Any, rc::Rc, sync::Arc};
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

/// The script value of an entry value: its string, or the File object of
/// its File value (FormData::Entry::GetFile, form_data.cc:379-397, with the
/// filename applied at insertion).
pub fn EntryScriptValue(store: &dyn FetchBindingsHost, value: EntryValue) -> HostValue {
    match value {
        EntryValue::String(text) => HostValue::String(text),
        EntryValue::File(file) => {
            let object = blob::Wrap(store, Blob::FromFile(file));
            store.NativeValue(object.id)
        }
    }
}

/// FormData::Entry::Trace: the File objects of `object`'s entries, when it
/// is a FormData (moved from the facade's Window store).
pub fn EntryFileObjects(
    object: &dyn interaction::dispatch::bindings::script_invocation::ScriptNativeObject,
    natives: &mut Vec<Rc<dyn interaction::dispatch::bindings::script_invocation::ScriptNativeObject>>,
) {
    if let Some(data) = object.AsAny().downcast_ref::<FormDataObject>() {
        data.Read(|data| {
            for entry in data.Entries() {
                if let EntryValue::File(file) = &entry.value {
                    natives.push(Blob::FromFile(file.clone()));
                }
            }
        });
    }
}

/// FormData::Entry(name, blob, filename) as a File value: a File keeps its
/// data owner unless a filename renames it; any other Blob becomes a File
/// named `filename`, or "blob" (form_data.cc:369-397).
pub fn EntryFile(blob: &Blob, filename: Option<String>) -> Arc<File> {
    match (blob.IsFile(), filename) {
        (true, None) => blob.Data().clone(),
        (true, Some(filename)) => blob.Data().CloneWithName(filename),
        (false, filename) => blob.Data().CloneWithName(filename.unwrap_or_else(|| "blob".into())),
    }
}

/// The receiver of one generated FormData member: wrapper `receiver` of
/// the Window's store.
pub struct FormDataBinding<'a> {
    pub store: &'a dyn FetchBindingsHost,
    pub receiver: u64,
}

impl FormDataBinding<'_> {
    fn Data(&self) -> IDLResult<Rc<FormDataObject>> {
        let object: Rc<dyn Any> = self
            .store
            .ScriptObject(self.receiver)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))?;
        object
            .downcast::<FormDataObject>()
            .map_err(|_| IDLException::TypeError("Illegal invocation".into()))
    }
    fn File(&self, value: HostObjectRef, filename: Option<DOMString>) -> IDLResult<Arc<File>> {
        let blob = blob::FromValue(self.store, &HostValue::Object(value)).ok_or_else(|| {
            IDLException::TypeError("parameter 2 is not of type 'Blob'.".into())
        })?;
        Ok(EntryFile(&blob, filename.map(|name| name.ToText())))
    }
    /// The entry values' File objects are traced from the FormData
    /// wrapper (FormData::Entry::Trace).
    fn Traced(&self, data: Rc<FormDataObject>) {
        self.store.Trace(data);
    }
}

impl FormDataImpl for FormDataBinding<'_> {
    /// FormData::append(name, value) (form_data.cc:150-152).
    fn append(&mut self, name: DOMString, value: DOMString) -> IDLResult<()> {
        self.Data()?
            .Mutate(|data| data.AppendString(name.ToText(), value.ToText()));
        Ok(())
    }
    /// FormData::append(name, blob, filename) (form_data.cc:154-163,
    /// 243-245).
    fn append_1(
        &mut self,
        name: DOMString,
        value: HostObjectRef,
        filename: Option<DOMString>,
    ) -> IDLResult<()> {
        let data = self.Data()?;
        let file = self.File(value, filename)?;
        data.Mutate(|data| data.AppendFile(name.ToText(), file));
        self.Traced(data);
        Ok(())
    }
    /// FormData::deleteEntry (form_data.cc:165-174).
    fn deleteEntry(&mut self, name: DOMString) -> IDLResult<()> {
        self.Data()?.Mutate(|data| data.Delete(&name.ToText()));
        Ok(())
    }
    /// FormData::get (form_data.cc:176-188).
    fn get(&mut self, name: DOMString) -> IDLResult<HostValue> {
        let value = self.Data()?.Read(|data| data.Get(&name.ToText()));
        Ok(value.map_or(HostValue::Null(JavaScriptNull), |value| {
            EntryScriptValue(self.store, value)
        }))
    }
    /// FormData::getAll (form_data.cc:190-206).
    fn getAll(&mut self, name: DOMString) -> IDLResult<Vec<HostValue>> {
        let values = self.Data()?.Read(|data| data.GetAll(&name.ToText()));
        Ok(values
            .into_iter()
            .map(|value| EntryScriptValue(self.store, value))
            .collect())
    }
    /// FormData::has (form_data.cc:208-214).
    fn has(&mut self, name: DOMString) -> IDLResult<bool> {
        Ok(self.Data()?.Read(|data| data.Has(&name.ToText())))
    }
    /// FormData::set(name, value) (form_data.cc:216-218, SetEntry 224-241).
    fn set(&mut self, name: DOMString, value: DOMString) -> IDLResult<()> {
        self.Data()?
            .Mutate(|data| data.Set(name.ToText(), EntryValue::String(value.ToText())));
        Ok(())
    }
    /// FormData::set(name, blob, filename) (form_data.cc:220-222).
    fn set_1(
        &mut self,
        name: DOMString,
        value: HostObjectRef,
        filename: Option<DOMString>,
    ) -> IDLResult<()> {
        let data = self.Data()?;
        let file = self.File(value, filename)?;
        data.Mutate(|data| data.Set(name.ToText(), EntryValue::File(file)));
        self.Traced(data);
        Ok(())
    }
    /// FormDataIterationSource::FetchNextItem (form_data.cc:52-75): the
    /// entry at `index` of the current list.
    fn iterationItem(&mut self, index: u32) -> IDLResult<Option<(DOMString, HostValue)>> {
        let entry = self.Data()?.Read(|data| data.EntryAt(index as usize));
        Ok(entry.map(|(name, value)| (DOMString::Text(name), EntryScriptValue(self.store, value))))
    }
}
