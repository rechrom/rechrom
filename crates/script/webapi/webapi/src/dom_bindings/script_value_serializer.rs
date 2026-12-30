//! The Window's platform objects in structured serialization: Blink's
//! V8ScriptValueSerializer::WriteDOMObject / ExtractTransferable /
//! FinalizeTransfer and V8ScriptValueDeserializer::ReadDOMObject
//! (bindings/core/v8/serialization/v8_script_value_serializer.cc:89-218,
//! 363-422, 435-951 and v8_script_value_deserializer.cc at
//! 6c1d401fcca5e1b0030563a90c2f2bba168e0c15) over this Window's wrapper
//! stores, for every SerializedScriptValue the realm makes (postMessage to
//! a Window, an iframe, a worker or a MessagePort, BroadcastChannel,
//! IndexedDB, history state, structuredClone).
//!
//! Serialized: Blob, File, FileList (their bytes travel inline: Rechrom
//! has no cross-thread BlobDataHandle registry), ImageData, ImageBitmap
//! (cloned with its pixels, or transferred: the source is neutered),
//! DOMPoint(ReadOnly), DOMRect(ReadOnly), DOMQuad, DOMMatrix(ReadOnly),
//! DOMException, a transferred MessagePort (by index) and a transferred
//! OffscreenCanvas. An OffscreenCanvas keeps its size and its placeholder
//! canvas (the placeholder's process-wide id, OffscreenCanvasPlaceholder):
//! transferred to a dedicated worker, whose bootstrap reads the same
//! payloads (`webapi_fetch::workers::worker_canvas`), it pushes its frames
//! to the placeholder from the worker thread. Not yet: transferable streams
//! (ReadableStream / WritableStream / TransformStream over a MessagePort
//! pipe; a stream in the transfer list "does not have a transferable
//! type"). Any other wrapper throws Blink's "<interface> object could not
//! be cloned.". CryptoKey is the bootstrap's (`subtle_crypto.js`).
//!
//! The delegate holds the stores weakly: the realm's namespace keeps it
//! for its lifetime and must not keep the Window alive.

use super::*;
use std::rc::Weak;
use std::sync::Arc;

use interaction::fileapi::{File, FileList};
use interaction::script::ScriptNativeObject;
use javascript::serialized_script_value::script_value_serializer::{
    serialization_tag as tag, ExtractTransferableResult, ScriptValueReader,
    ScriptValueSerializerDelegate, ScriptValueWriter, WriteDOMObjectResult,
};
use webapi_canvas::canvas_rendering_context_2d::ImageDataObject;
use webapi_canvas::image_bitmap::ImageBitmapObject;
use webapi_canvas::offscreen_canvas::{CreateOffscreenCanvasObject, OffscreenCanvasObject};
use webapi_dom::dom_matrix::DOMMatrixNative;
use webapi_dom::dom_point::DOMPointNative;
use webapi_dom::dom_quad::DOMQuadNative;
use webapi_dom::geometry::{DOMRectNative, GeometryObject, GeometryWrappers};
use webapi_dom::script_wrappers::NativeGeometry;
use webapi_events::data_transfer::{DataTransferStore, WindowDataTransfer as _};
use webapi_fetch::blob::Blob;
use webapi_fetch::messaging::MessagePort;

type Store = super::window_store::WindowWrapperStore;
type Records = RefCell<foundation::IdMap<HostObjectId, HashMap<String, HostValue>>>;

/// V8ScriptValueSerializer / V8ScriptValueDeserializer over one Document
/// namespace of the Window.
pub(super) struct WindowScriptValueSerializer {
    canvas: webapi_bindings::bootstrap::CanvasModules,
    dom_geometry: bool,
    svg_dom: bool,
    native_store: Weak<Store>,
    window_store: Weak<Store>,
    document: Weak<RefCell<DOM>>,
    records: Weak<Records>,
    classes: Weak<RefCell<HashMap<HostObjectId, &'static str>>>,
    next_id: Weak<Cell<HostObjectId>>,
    host_graph: Weak<DOMHostGraph>,
    events: Weak<RefCell<webapi_events::bound_events::BoundEvents>>,
}

fn CloneError(message: &str) -> WriteDOMObjectResult {
    WriteDOMObjectResult::Error(message.to_owned())
}

/// V8ScriptValueSerializer::WriteFile (v8_script_value_serializer.cc:
/// 892-925): path, name, relative path, uuid, type, the metadata flag,
/// size, last modified and user visibility; then (Rechrom) the bytes.
fn WriteFile(file: &Arc<File>, last_modified: i64, writer: &mut ScriptValueWriter<'_>) -> Result<(), String> {
    let bytes = file
        .ReadBytesSync()
        .map_err(|_| format!("The File '{}' could not be read.", file.name()))?;
    writer.WriteUTF8String(if file.HasBackingFile() { file.GetPath() } else { "" });
    writer.WriteUTF8String(file.name());
    writer.WriteUTF8String(file.webkitRelativePath());
    writer.WriteUTF8String("");
    writer.WriteUTF8String(file.type_());
    writer.WriteUint32(1);
    writer.WriteUint64(bytes.len() as u64);
    writer.WriteDouble(last_modified as f64);
    writer.WriteUint32(file.IsUserVisible() as u32);
    writer.WriteRawBytes(&bytes);
    Ok(())
}

/// V8ScriptValueDeserializer::ReadFile: the File of WriteFile's fields.
fn ReadFile(reader: &mut ScriptValueReader<'_>) -> Option<Arc<File>> {
    let path = reader.ReadUTF8String()?;
    let name = reader.ReadUTF8String()?;
    let relative_path = reader.ReadUTF8String()?;
    let _uuid = reader.ReadUTF8String()?;
    let content_type = reader.ReadUTF8String()?;
    let _has_metadata = reader.ReadUint32()?;
    let _size = reader.ReadUint64()?;
    let last_modified = reader.ReadDouble()?;
    let user_visible = reader.ReadUint32()? != 0;
    let bytes: Arc<[u8]> = Arc::from(reader.ReadRawBytes()?);
    let last_modified = if last_modified.is_finite() {
        last_modified as i64
    } else {
        File::NowMilliseconds()
    };
    Some(if !relative_path.is_empty() {
        File::CreateWithRelativePath(path, name, relative_path, content_type, last_modified, bytes)
    } else if user_visible || !path.is_empty() {
        File::CreateForUserProvidedFile(path, name, content_type, last_modified, bytes)
    } else {
        File::Create(name, content_type, last_modified, bytes)
    })
}

fn ReadDoubles<const N: usize>(reader: &mut ScriptValueReader<'_>) -> Option<[f64; N]> {
    let mut values = [0.0; N];
    for value in &mut values {
        *value = reader.ReadDouble()?;
    }
    Some(values)
}

impl WindowScriptValueSerializer {
    pub(super) fn new(bindings: &DOMJavaScriptBindings) -> Self {
        Self {
            canvas: bindings.canvas_modules,
            svg_dom: bindings.svg_properties.is_some(),
            dom_geometry: crate::modules::DOMGeometry::installed(&bindings.services.host.web_api),
            native_store: Rc::downgrade(&bindings.native_store),
            window_store: Rc::downgrade(&bindings.window_store),
            document: Rc::downgrade(&bindings.document),
            records: Rc::downgrade(&bindings.records),
            classes: Rc::downgrade(&bindings.native_record_classes),
            next_id: Rc::downgrade(&bindings.next_collection_id),
            host_graph: Rc::downgrade(&bindings.host_graph),
            events: Rc::downgrade(&bindings.services.events),
        }
    }

    fn ImageDataObject<'a>(&self, object: &'a dyn std::any::Any) -> Option<&'a ImageDataObject> {
        if crate::modules::ImageData::AVAILABLE && self.canvas.image_data {
            object.downcast_ref()
        } else {
            None
        }
    }

    fn ImageBitmapObject<'a>(&self, object: &'a dyn std::any::Any) -> Option<&'a ImageBitmapObject> {
        if crate::modules::ImageBitmap::AVAILABLE && self.canvas.image_bitmap {
            object.downcast_ref()
        } else {
            None
        }
    }

    fn OffscreenCanvasObject<'a>(&self, object: &'a dyn std::any::Any) -> Option<&'a OffscreenCanvasObject> {
        if crate::modules::OffscreenCanvas::AVAILABLE && self.canvas.offscreen {
            object.downcast_ref()
        } else {
            None
        }
    }

    /// The native object bound to wrapper `id` (this Document's store,
    /// then the Window's) and the store holding it.
    fn Native(&self, id: HostObjectId) -> Option<(Rc<Store>, Rc<dyn ScriptNativeObject>)> {
        [&self.native_store, &self.window_store].into_iter().find_map(|store| {
            let store = store.upgrade()?;
            let native = store.BoundNativeObject(id)?;
            Some((store, native))
        })
    }

    /// The DOMException record `id` (`dom_exception_records`).
    fn DOMExceptionFields(&self, id: HostObjectId) -> Option<(String, String)> {
        let classes = self.classes.upgrade()?;
        if classes.borrow().get(&id) != Some(&"DOMException") {
            return None;
        }
        let records = self.records.upgrade()?;
        let records = records.borrow();
        let fields = records.get(&id)?;
        let text = |field: &str| match fields.get(field) {
            Some(HostValue::String(text)) => text.clone(),
            Some(HostValue::String16(units)) => String::from_utf16_lossy(units),
            _ => String::new(),
        };
        Some((text("name"), text("message")))
    }

    /// The interface of a node wrapper (the prototype the bindings give it).
    fn NodeInterfaceName(&self, id: HostObjectId) -> Option<&'static str> {
        let document = self.document.upgrade()?;
        let owner = document.try_borrow().ok()?;
        let document = owner.GetDocument();
        let index = document.FindNodeById(id)?;
        Some(webapi_dom::bindings::WrapperInterfaceName(
            document,
            index,
            &webapi_html::bindings::InterfaceName,
            self.svg_dom,
        ))
    }

    /// WriteHostObject's failure for a wrapper WriteDOMObject does not
    /// write: "<interface> object could not be cloned." (V8DOMWrapper::
    /// IsWrapper failing: "An object could not be cloned.").
    fn NotSerializable(&self, id: HostObjectId, native: Option<&Rc<dyn ScriptNativeObject>>) -> WriteDOMObjectResult {
        let interface = native
            .map(|native| native.ScriptInterfaceName())
            .or_else(|| {
                let classes = self.classes.upgrade()?;
                let interface = classes.borrow().get(&id).copied();
                interface
            })
            .or_else(|| self.NodeInterfaceName(id))
            .map(str::to_owned)
            .or_else(|| self.EventInterfaceName(id));
        match interface {
            Some(interface) => WriteDOMObjectResult::NotSerializable(interface),
            None => CloneError("An object could not be cloned."),
        }
    }

    /// The interface of an Event wrapper (Event::InterfaceName; a
    /// PointerEvent's own).
    fn EventInterfaceName(&self, id: HostObjectId) -> Option<String> {
        let events = self.events.upgrade()?;
        let events = events.try_borrow().ok()?;
        let event = events.NativeEvent(id)?;
        let event = event.borrow();
        let interface = if event.IsPointerEvent() {
            "PointerEvent".to_owned()
        } else {
            event.InterfaceName().to_owned()
        };
        Some(interface)
    }

    fn WriteBlob(blob: &Blob, writer: &mut ScriptValueWriter<'_>) -> WriteDOMObjectResult {
        if blob.IsFile() {
            writer.WriteTag(tag::kFileTag);
            return match WriteFile(blob.Data(), blob.LastModified(), writer) {
                Ok(()) => WriteDOMObjectResult::Written,
                Err(message) => WriteDOMObjectResult::Error(message),
            };
        }
        let Ok(bytes) = blob.Bytes() else {
            return CloneError("The Blob could not be read.");
        };
        // kBlobTag: uuid, type, size (v8_script_value_serializer.cc:
        // 437-454); the BlobDataHandle's bytes follow.
        writer.WriteTag(tag::kBlobTag);
        writer.WriteUTF8String("");
        writer.WriteUTF8String(blob.Type());
        writer.WriteUint64(bytes.len() as u64);
        writer.WriteRawBytes(&bytes);
        WriteDOMObjectResult::Written
    }

    fn WriteImageBitmap(
        object: &ImageBitmapObject,
        transfer_index: Option<u32>,
        writer: &mut ScriptValueWriter<'_>,
    ) -> WriteDOMObjectResult {
        let bitmap = &object.0;
        if bitmap.IsNeutered() {
            return CloneError("An ImageBitmap is detached and could not be cloned.");
        }
        if !bitmap.OriginClean() {
            return CloneError(if transfer_index.is_some() {
                "Non-origin-clean ImageBitmap cannot be transferred."
            } else {
                "Non-origin-clean ImageBitmap cannot be cloned."
            });
        }
        let Some(image) = bitmap.BitmapImage() else {
            return CloneError("An ImageBitmap could not be read successfully.");
        };
        let length = image.width as usize * image.height as usize * 4;
        let Some(pixels) = image.pixels.get(..length) else {
            return CloneError("An ImageBitmap could not be read successfully.");
        };
        // kImageBitmapTag with its settings, size and pixels; a transferred
        // bitmap (kImageBitmapTransferTag) carries its frame the same way
        // (Rechrom: no ImageBitmapContents array beside the value).
        writer.WriteTag(if transfer_index.is_some() {
            tag::kImageBitmapTransferTag
        } else {
            tag::kImageBitmapTag
        });
        writer.WriteUint32(matches!(image.alpha, canvas::canvas_pattern::Canvas2DImageAlpha::Premultiplied) as u32);
        writer.WriteUint32(image.origin_clean as u32);
        writer.WriteUint32(image.width);
        writer.WriteUint32(image.height);
        writer.WriteRawBytes(pixels);
        WriteDOMObjectResult::Written
    }

    fn WriteGeometry(&self, object: &GeometryObject, writer: &mut ScriptValueWriter<'_>) -> WriteDOMObjectResult {
        match object {
            GeometryObject::Rect(rect) => {
                writer.WriteTag(if rect.writable { tag::kDOMRectTag } else { tag::kDOMRectReadOnlyTag });
                for value in [&rect.x, &rect.y, &rect.width, &rect.height] {
                    writer.WriteDouble(value.get());
                }
            }
            _ if !crate::modules::DOMGeometry::AVAILABLE || !self.dom_geometry => {
                return WriteDOMObjectResult::NotSerializable("DOMGeometry".into());
            }
            GeometryObject::Point(point) => {
                writer.WriteTag(if point.writable { tag::kDOMPointTag } else { tag::kDOMPointReadOnlyTag });
                for value in [&point.x, &point.y, &point.z, &point.w] {
                    writer.WriteDouble(value.get());
                }
            }
            GeometryObject::Quad(quad) => {
                writer.WriteTag(tag::kDOMQuadTag);
                for point in &quad.points {
                    for value in [&point.x, &point.y, &point.z, &point.w] {
                        writer.WriteDouble(value.get());
                    }
                }
            }
            GeometryObject::Matrix(matrix) => {
                if matrix.is2d.get() {
                    writer.WriteTag(if matrix.writable {
                        tag::kDOMMatrix2DTag
                    } else {
                        tag::kDOMMatrix2DReadOnlyTag
                    });
                    // a, b, c, d, e, f.
                    for value in [matrix.m11(), matrix.m12(), matrix.m21(), matrix.m22(), matrix.m41(), matrix.m42()] {
                        writer.WriteDouble(value);
                    }
                } else {
                    writer.WriteTag(if matrix.writable { tag::kDOMMatrixTag } else { tag::kDOMMatrixReadOnlyTag });
                    for value in [
                        matrix.m11(), matrix.m12(), matrix.m13(), matrix.m14(),
                        matrix.m21(), matrix.m22(), matrix.m23(), matrix.m24(),
                        matrix.m31(), matrix.m32(), matrix.m33(), matrix.m34(),
                        matrix.m41(), matrix.m42(), matrix.m43(), matrix.m44(),
                    ] {
                        writer.WriteDouble(value);
                    }
                }
            }
            GeometryObject::List(_) => return WriteDOMObjectResult::NotSerializable("DOMRectList".into()),
        }
        WriteDOMObjectResult::Written
    }

    /// ReadDOMObject's new geometry object, wrapped in the Document's store.
    fn ReadGeometry(&self, tag: u8, reader: &mut ScriptValueReader<'_>) -> Option<HostValue> {
        let object = match tag {
            tag::kDOMRectTag | tag::kDOMRectReadOnlyTag => {
                let [x, y, width, height] = ReadDoubles::<4>(reader)?;
                GeometryObject::Rect(Rc::new(DOMRectNative::new(x, y, width, height, tag == tag::kDOMRectTag)))
            }
            _ if !crate::modules::DOMGeometry::AVAILABLE || !self.dom_geometry => return None,
            tag::kDOMPointTag | tag::kDOMPointReadOnlyTag => {
                let [x, y, z, w] = ReadDoubles::<4>(reader)?;
                GeometryObject::Point(Rc::new(DOMPointNative::new(x, y, z, w, tag == tag::kDOMPointTag)))
            }
            tag::kDOMQuadTag => {
                let values = ReadDoubles::<16>(reader)?;
                let point = |i: usize| {
                    Rc::new(DOMPointNative::new(values[i * 4], values[i * 4 + 1], values[i * 4 + 2], values[i * 4 + 3], true))
                };
                GeometryObject::Quad(Rc::new(DOMQuadNative {
                    points: [point(0), point(1), point(2), point(3)],
                }))
            }
            tag::kDOMMatrixTag | tag::kDOMMatrixReadOnlyTag => {
                let values = ReadDoubles::<16>(reader)?;
                GeometryObject::Matrix(Rc::new(DOMMatrixNative::FromSequence(&values, tag == tag::kDOMMatrixTag)))
            }
            tag::kDOMMatrix2DTag | tag::kDOMMatrix2DReadOnlyTag => {
                let values = ReadDoubles::<6>(reader)?;
                GeometryObject::Matrix(Rc::new(DOMMatrixNative::FromSequence(&values, tag == tag::kDOMMatrix2DTag)))
            }
            _ => return None,
        };
        let store = self.native_store.upgrade()?;
        Some(HostValue::Object(GeometryWrappers::GeometryWrapper(&*store, object)))
    }
}

impl ScriptValueSerializerDelegate for WindowScriptValueSerializer {
    /// V8ScriptValueSerializer::ExtractTransferable
    /// (v8_script_value_serializer.cc:89-218) for the Window's
    /// transferable platform objects; TransferImageBitmaps' detached check
    /// (serialized_script_value.cc).
    fn ExtractTransferable(&self, id: HostObjectId, index: usize) -> ExtractTransferableResult {
        let Some((_, native)) = self.Native(id) else {
            return ExtractTransferableResult::NotTransferable;
        };
        let any = native.AsAny();
        if any.is::<MessagePort>() {
            return ExtractTransferableResult::Transferable("MessagePort");
        }
        if let Some(bitmap) = self.ImageBitmapObject(any) {
            if bitmap.0.IsNeutered() {
                return ExtractTransferableResult::Error(format!(
                    "ImageBitmap at index {index} is already detached."
                ));
            }
            return ExtractTransferableResult::Transferable("ImageBitmap");
        }
        if self.OffscreenCanvasObject(any).is_some() {
            return ExtractTransferableResult::Transferable("OffscreenCanvas");
        }
        ExtractTransferableResult::NotTransferable
    }

    /// V8ScriptValueSerializer::WriteDOMObject
    /// (v8_script_value_serializer.cc:435-890).
    fn WriteDOMObject(
        &self,
        id: HostObjectId,
        transfer_index: Option<u32>,
        writer: &mut ScriptValueWriter<'_>,
    ) -> WriteDOMObjectResult {
        if let Some((name, message)) = self.DOMExceptionFields(id) {
            // kDOMExceptionTag: name, message and the unused stack.
            writer.WriteTag(tag::kDOMExceptionTag);
            writer.WriteUTF8String(&name);
            writer.WriteUTF8String(&message);
            writer.WriteUTF8String("");
            return WriteDOMObjectResult::Written;
        }
        let Some((store, native)) = self.Native(id) else {
            return self.NotSerializable(id, None);
        };
        let any = native.AsAny();
        if let Some(blob) = any.downcast_ref::<Blob>() {
            return Self::WriteBlob(blob, writer);
        }
        if native.ScriptInterfaceName() == "FileList" {
            if let Some(list) = store.InputFileListFromValue(&HostValue::Object(HostObjectRef { id })) {
                return WriteFileList(&list, writer);
            }
        }
        if let Some(bitmap) = self.ImageBitmapObject(any) {
            return Self::WriteImageBitmap(bitmap, transfer_index, writer);
        }
        if let Some(image_data) = self.ImageDataObject(any) {
            let (width, height, data) = image_data.SerializedPixels(&mut |array: &HostValue| writer.ReadTypedArray(array));
            writer.WriteTag(tag::kImageDataTag);
            writer.WriteUint32(width);
            writer.WriteUint32(height);
            writer.WriteRawBytes(&data);
            return WriteDOMObjectResult::Written;
        }
        if let Some(geometry) = any.downcast_ref::<NativeGeometry>() {
            return self.WriteGeometry(&geometry.0, writer);
        }
        if any.is::<MessagePort>() {
            let Some(index) = transfer_index else {
                return CloneError("A MessagePort could not be cloned because it was not transferred.");
            };
            writer.WriteTag(tag::kMessagePortTag);
            writer.WriteUint32(index);
            return WriteDOMObjectResult::Written;
        }
        if let Some(canvas) = self.OffscreenCanvasObject(any) {
            if transfer_index.is_none() {
                return CloneError("An OffscreenCanvas could not be cloned because it was not transferred.");
            }
            if canvas.canvas.IsNeutered() {
                return CloneError("An OffscreenCanvas could not be transferred because it was detached.");
            }
            // Blink throws InvalidStateError here; the delegate reports a
            // DataCloneError with Blink's message.
            if canvas.canvas.ContextType().is_some() {
                return CloneError("An OffscreenCanvas could not be transferred because it had a rendering context.");
            }
            // kOffscreenCanvasTransferTag: width, height and the
            // placeholder canvas's id (0 without one); the canvas's index
            // into a transfer array is not written (Rechrom moves no
            // OffscreenCanvas object beside the value).
            writer.WriteTag(tag::kOffscreenCanvasTransferTag);
            writer.WriteUint32(canvas.canvas.Width());
            writer.WriteUint32(canvas.canvas.Height());
            writer.WriteUint64(canvas.canvas.Placeholder().map_or(0, |placeholder| placeholder.Id()));
            return WriteDOMObjectResult::Written;
        }
        let interface = native.ScriptInterfaceName();
        if interface == "ReadableStream"
            || (crate::modules::StreamPipes::AVAILABLE && matches!(interface, "WritableStream" | "TransformStream"))
        {
            return WriteDOMObjectResult::Error(format!(
                "A {interface} could not be cloned because it was not transferred."
            ));
        }
        self.NotSerializable(id, Some(&native))
    }

    /// FinalizeTransfer: a transferred ImageBitmap gives up its frame
    /// (ImageBitmap::Transfer), a transferred OffscreenCanvas is neutered.
    fn FinalizeTransfer(&self, ids: &[HostObjectId]) {
        for &id in ids {
            let Some((_, native)) = self.Native(id) else {
                continue;
            };
            if let Some(bitmap) = self.ImageBitmapObject(native.AsAny()) {
                let _ = bitmap.0.Transfer();
            } else if let Some(canvas) = self.OffscreenCanvasObject(native.AsAny()) {
                canvas.canvas.SetNeutered();
            }
        }
    }

    /// V8ScriptValueDeserializer::ReadDOMObject (v8_script_value_
    /// deserializer.cc): a new platform object of this Document's store.
    fn ReadDOMObject(&self, tag: u8, reader: &mut ScriptValueReader<'_>) -> Option<HostValue> {
        let store = self.native_store.upgrade()?;
        let wrap = |object: Rc<dyn ScriptNativeObject>| {
            HostValue::Object(HostObjectRef {
                id: store.EnsureObject(object),
            })
        };
        match tag {
            tag::kBlobTag => {
                let _uuid = reader.ReadUTF8String()?;
                let content_type = reader.ReadUTF8String()?;
                let _size = reader.ReadUint64()?;
                let bytes: Arc<[u8]> = Arc::from(reader.ReadRawBytes()?);
                Some(wrap(Blob::FromBytes(bytes, content_type) as Rc<dyn ScriptNativeObject>))
            }
            tag::kFileTag => {
                let file = ReadFile(reader)?;
                Some(DataTransferStore::FileValue(&*store, file))
            }
            tag::kFileListTag => {
                let length = reader.ReadUint32()?;
                let list = Rc::new(FileList::default());
                for _ in 0..length {
                    list.Append(ReadFile(reader)?);
                }
                Some(store.InputTransferFilesValue(list))
            }
            tag::kImageDataTag if crate::modules::ImageData::AVAILABLE && self.canvas.image_data => {
                let width = reader.ReadUint32()?;
                let height = reader.ReadUint32()?;
                let mut data = reader.ReadRawBytes()?.to_vec();
                // A detached ImageData serialized no pixels.
                if data.is_empty() {
                    data = vec![0; (width as usize).checked_mul(height as usize)?.checked_mul(4)?];
                }
                let image_data = ImageDataObject::FromSerializedPixels(width, height, data)?;
                Some(wrap(Rc::new(image_data) as Rc<dyn ScriptNativeObject>))
            }
            tag::kImageBitmapTag | tag::kImageBitmapTransferTag if crate::modules::ImageBitmap::AVAILABLE && self.canvas.image_bitmap => {
                use canvas::canvas_pattern::{Canvas2DImage, Canvas2DImageAlpha};
                let premultiplied = reader.ReadUint32()? != 0;
                let origin_clean = reader.ReadUint32()? != 0;
                let width = reader.ReadUint32()?;
                let height = reader.ReadUint32()?;
                let pixels = reader.ReadRawBytes()?.to_vec();
                let alpha = if premultiplied {
                    Canvas2DImageAlpha::Premultiplied
                } else {
                    Canvas2DImageAlpha::Unpremultiplied
                };
                let image = Canvas2DImage::new(width, height, Arc::new(pixels.into()), alpha, origin_clean)?;
                let bitmap = canvas::image_bitmap::ImageBitmap::FromImage(image);
                Some(wrap(Rc::new(ImageBitmapObject(bitmap)) as Rc<dyn ScriptNativeObject>))
            }
            // V8ScriptValueDeserializer::ReadDOMObject's
            // kOffscreenCanvasTransferTag: a new OffscreenCanvas of the size
            // that keeps its placeholder (SetPlaceholderCanvasId). Only a
            // worker's canvas pushes frames from off this thread; one that
            // moved between this thread's Windows has no DOM id for the
            // Page's DidDraw door.
            tag::kOffscreenCanvasTransferTag if crate::modules::OffscreenCanvas::AVAILABLE && self.canvas.offscreen => {
                let width = reader.ReadUint32()?;
                let height = reader.ReadUint32()?;
                let placeholder = canvas::offscreen_canvas_placeholder::OffscreenCanvasPlaceholder::FromId(
                    reader.ReadUint64()?,
                );
                let canvas = canvas::offscreen_canvas::OffscreenCanvas::WithPlaceholder(
                    width,
                    height,
                    None,
                    placeholder,
                );
                Some(HostValue::Object(CreateOffscreenCanvasObject(&*store, canvas)))
            }
            tag::kMessagePortTag => {
                let index = reader.ReadUint32()?;
                reader.MessagePort(index)
            }
            tag::kDOMExceptionTag => {
                let name = reader.ReadUTF8String()?;
                let message = reader.ReadUTF8String()?;
                let _stack = reader.ReadUTF8String()?;
                let (next_id, classes, records, graph) = (
                    self.next_id.upgrade()?,
                    self.classes.upgrade()?,
                    self.records.upgrade()?,
                    self.host_graph.upgrade()?,
                );
                Some(DOMJavaScriptBindings::CreateDOMExceptionRecord(
                    &next_id,
                    &classes,
                    &records,
                    &graph,
                    HostValue::String(name),
                    HostValue::String(message),
                ))
            }
            _ => self.ReadGeometry(tag, reader),
        }
    }
}

/// kFileListTag: the length, then each File (v8_script_value_serializer.cc:
/// 466-479).
fn WriteFileList(list: &FileList, writer: &mut ScriptValueWriter<'_>) -> WriteDOMObjectResult {
    writer.WriteTag(tag::kFileListTag);
    writer.WriteUint32(list.length());
    for index in 0..list.length() {
        let Some(file) = list.item(index) else {
            return CloneError("A FileList could not be read.");
        };
        let last_modified = file.TryLastModified().unwrap_or_else(|_| File::NowMilliseconds());
        if let Err(message) = WriteFile(&file, last_modified, writer) {
            return WriteDOMObjectResult::Error(message);
        }
    }
    WriteDOMObjectResult::Written
}
