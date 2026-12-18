//! WebAPI topic: Blink core/fileapi and core/html/forms FormData values
//! (File, FileList, FormData, EncodedFormData, blob URL data; crate
//! `interaction_event_dispatch`).

pub use interaction_event_dispatch::core::fileapi::blob_url_registry::{
    BlobData, BlobURLRegistry, MappingStatus,
};
pub use interaction_event_dispatch::core::fileapi::encoded_form_data::{
    EncodedFormData, EncodedFormDataElement,
};
pub use interaction_event_dispatch::core::fileapi::file::File;
pub use interaction_event_dispatch::core::fileapi::file_list::FileList;
pub use interaction_event_dispatch::core::fileapi::form_data::{
    EncodeStringAsFormData, EntryValue, FormData, GenerateUniqueBoundaryString,
};
pub use interaction_event_dispatch::core::fileapi::form_data_object::{
    FormDataConstructionError, FormDataObject,
};
