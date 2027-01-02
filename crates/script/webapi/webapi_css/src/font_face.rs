//! FontFace (Chromium core/css/font_face.cc at 6c1d401f): the generated
//! FontFace interface over the Document's face owner
//! (`dom::font_loading::FontFace`), and the promises FontFace.loaded /
//! load() and FontFaceSet.load settle when the faces finish loading.
//!
//! The face itself, its descriptors, load status and callbacks are the DOM
//! owner's; creating it, parsing a descriptor and loading its sources go
//! through the Page's `FontFaceHost` door (the Document's resource fetcher,
//! which also publishes loaded connected faces to the font engine's
//! FontFaceCache). A promise is a JavaScript promise capability this area
//! creates with the realm runtime; the DOM owner settles it through
//! `FontFaceLoadedPromise` / `FontFaceArrayPromise` from its posted
//! DOM-manipulation task (FontFace::SetLoadStatus, font_face.cc:573-605),
//! and the settlement runs as a task of the Window with the realm runtime.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dom::font_loading::{
    FontFace as DOMFontFace, FontFaceArrayPromise, FontFaceError,
    FontFaceLoadStatus as DOMFontFaceLoadStatus, FontFaceLoadedPromise,
};
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind, JavaScriptFunction,
    JavaScriptHostRuntime,
};
use webapi_bindings::host_result::value;
use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::bindings::CSSBindingServices;
use crate::doors::{FontFaceHost, FontFaceSourceInit};
use crate::idl::{FontFaceDescriptors, FontFaceImpl, FontFaceLoadStatus};

/// Post one task with the realm runtime on the Window's task queue
/// (ExecutionContext::GetTaskRunner(kDOMManipulation)); false when the
/// Window has no task runner bound.
pub type WindowTaskPoster = Rc<dyn Fn(Box<dyn FnOnce(&mut dyn JavaScriptHostRuntime)>) -> bool>;

/// The receiver of one generated FontFace member: the face (`None` for the
/// constructor).
pub struct FontFaceBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub face: Option<Rc<DOMFontFace>>,
}

fn IllegalInvocation() -> IDLException {
    IDLException::TypeError("Illegal invocation".into())
}

/// A FontFaceError as the DOMException the binding throws.
fn ToException(error: FontFaceError) -> IDLException {
    IDLException::DOM(error.name, error.message.Utf8())
}

impl FontFaceBinding<'_, '_> {
    fn Face(&self) -> IDLResult<&Rc<DOMFontFace>> {
        self.face.as_ref().ok_or_else(IllegalInvocation)
    }
    fn Host(&self) -> IDLResult<Rc<dyn FontFaceHost>> {
        self.services
            .doors
            .borrow()
            .font_faces
            .clone()
            .ok_or_else(|| IDLException::TypeError("The document has no font resources.".into()))
    }
    /// FontFace::style() ... sizeAdjust() (font_face.cc:298-344).
    fn Descriptor(&self, name: &str) -> IDLResult<DOMString> {
        let text = self.Face()?.DescriptorTextByName(name).ok_or_else(IllegalInvocation)?;
        Ok(DOMString::Text(text.Utf8()))
    }
    /// FontFace::setStyle ... setSizeAdjust (font_face.cc:356-473):
    /// FontFace::SetPropertyFromString, which throws SyntaxError for a value
    /// that does not parse and invalidates the face's FontFaceCache entry
    /// when its selection capabilities changed.
    fn SetDescriptor(&mut self, name: &str, value: DOMString) -> IDLResult<()> {
        let face = self.Face()?.clone();
        self.Host()?
            .SetDescriptor(&face, name, &value.ToText())
            .map_err(ToException)
    }
}

// cpp: third_party/blink/renderer/core/css/font_face.cc
impl FontFaceImpl for FontFaceBinding<'_, '_> {
    /// FontFace::Create (font_face.cc:141-192): a string source is parsed as
    /// the `src` descriptor (SyntaxError on the face when it is no value
    /// list), binary data is decoded synchronously (InitCSSFontFace with
    /// data, 996-1019); the FontFaceDescriptors members are set by
    /// SetPropertyFromString (260-291).
    fn Constructor(
        &mut self,
        family: DOMString,
        source: HostValue,
        descriptors: FontFaceDescriptors,
    ) -> IDLResult<HostObjectRef> {
        let host = self.Host()?;
        let source = match source {
            HostValue::String(text) => FontFaceSourceInit::CSS(text),
            HostValue::String16(units) => FontFaceSourceInit::CSS(String::from_utf16_lossy(&units)),
            HostValue::Bytes(bytes) => FontFaceSourceInit::Binary(bytes.to_vec()),
            _ => {
                return Err(IDLException::TypeError(
                    "Failed to construct 'FontFace': The provided value is not of type '(ArrayBuffer or ArrayBufferView or DOMString)'.".into(),
                ))
            }
        };
        let values = [
            ("style", descriptors.style.ToText()),
            ("weight", descriptors.weight.ToText()),
            ("stretch", descriptors.stretch.ToText()),
            ("unicodeRange", descriptors.unicodeRange.ToText()),
            ("variant", descriptors.variant.ToText()),
            ("featureSettings", descriptors.featureSettings.ToText()),
            ("variationSettings", descriptors.variationSettings.ToText()),
            ("display", descriptors.display.ToText()),
            ("ascentOverride", descriptors.ascentOverride.ToText()),
            ("descentOverride", descriptors.descentOverride.ToText()),
            ("lineGapOverride", descriptors.lineGapOverride.ToText()),
            ("sizeAdjust", descriptors.sizeAdjust.ToText()),
        ];
        let pairs: Vec<(&str, &str)> = values
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let face = host
            .Create(&family.ToText(), source, &pairs)
            .ok_or_else(|| IDLException::TypeError("The document has no font resources.".into()))?;
        Ok(self.services.wrappers.FontFace(&face))
    }
    /// FontFace::family (font_face.cc:293-296).
    fn family(&self) -> IDLResult<DOMString> {
        let face = self.Face()?;
        let name = face.Family();
        Ok(DOMString::Text(if face.FontFamilyNeedsQuoting() {
            style::queries::SerializeFontFamily(&name).Utf8()
        } else {
            name.Utf8()
        }))
    }
    /// FontFace::setFamily (font_face.cc:346-354): the face's family, then
    /// InvalidateFontFaceOnDescriptorUpdate (the DOM owner reports the
    /// descriptor change to the Document's resources).
    fn setFamily(&mut self, value: DOMString) -> IDLResult<()> {
        self.Face()?
            .SetFamily(foundation::AtomicString::from_str(&value.ToText()));
        Ok(())
    }
    fn style(&self) -> IDLResult<DOMString> {
        self.Descriptor("style")
    }
    fn setStyle(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("style", value)
    }
    fn weight(&self) -> IDLResult<DOMString> {
        self.Descriptor("weight")
    }
    fn setWeight(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("weight", value)
    }
    fn stretch(&self) -> IDLResult<DOMString> {
        self.Descriptor("stretch")
    }
    fn setStretch(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("stretch", value)
    }
    fn unicodeRange(&self) -> IDLResult<DOMString> {
        self.Descriptor("unicodeRange")
    }
    fn setUnicodeRange(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("unicodeRange", value)
    }
    fn variant(&self) -> IDLResult<DOMString> {
        self.Descriptor("variant")
    }
    fn setVariant(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("variant", value)
    }
    fn featureSettings(&self) -> IDLResult<DOMString> {
        self.Descriptor("featureSettings")
    }
    fn setFeatureSettings(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("featureSettings", value)
    }
    fn variationSettings(&self) -> IDLResult<DOMString> {
        self.Descriptor("variationSettings")
    }
    fn setVariationSettings(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("variationSettings", value)
    }
    fn display(&self) -> IDLResult<DOMString> {
        self.Descriptor("display")
    }
    fn setDisplay(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("display", value)
    }
    fn ascentOverride(&self) -> IDLResult<DOMString> {
        self.Descriptor("ascentOverride")
    }
    fn setAscentOverride(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("ascentOverride", value)
    }
    fn descentOverride(&self) -> IDLResult<DOMString> {
        self.Descriptor("descentOverride")
    }
    fn setDescentOverride(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("descentOverride", value)
    }
    fn lineGapOverride(&self) -> IDLResult<DOMString> {
        self.Descriptor("lineGapOverride")
    }
    fn setLineGapOverride(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("lineGapOverride", value)
    }
    fn sizeAdjust(&self) -> IDLResult<DOMString> {
        self.Descriptor("sizeAdjust")
    }
    fn setSizeAdjust(&mut self, value: DOMString) -> IDLResult<()> {
        self.SetDescriptor("sizeAdjust", value)
    }
    /// FontFace::status (font_face.cc:559-571).
    fn status(&self) -> IDLResult<FontFaceLoadStatus> {
        Ok(match self.Face()?.LoadStatus() {
            DOMFontFaceLoadStatus::Unloaded => FontFaceLoadStatus::Unloaded,
            DOMFontFaceLoadStatus::Loading => FontFaceLoadStatus::Loading,
            DOMFontFaceLoadStatus::Loaded => FontFaceLoadStatus::Loaded,
            DOMFontFaceLoadStatus::Error => FontFaceLoadStatus::Error,
        })
    }
}

/// A DOMException of `name` and `message` in the current realm (the
/// rejection value of a font promise, DOMException::Create): constructed
/// through the realm's DOMException interface object, so it is the
/// generated native DOMException.
fn NewDOMException(runtime: &mut dyn JavaScriptHostRuntime, name: &str, message: &str) -> HostValue {
    let global = runtime.GlobalObject();
    let constructor = runtime.GetProperty(&global, "DOMException");
    if constructor.thrown.is_none() && constructor.exception.is_none() {
        let created = runtime.Construct(
            &constructor.value,
            &[HostValue::String(message.into()), HostValue::String(name.into())],
            &constructor.value,
        );
        if created.thrown.is_none() && created.exception.is_none() {
            return created.value;
        }
    }
    runtime.NewError(JavaScriptExceptionKind::kRuntimeError, message)
}

/// Call `function` (a promise capability's resolve or reject) with `value`.
fn Settle(runtime: &mut dyn JavaScriptHostRuntime, function: JavaScriptFunction, value: HostValue) {
    let _ = runtime.CallValue(
        &HostValue::JavaScriptFunction(function),
        &HostValue::default(),
        &[value],
    );
}

/// FontFace::LoadedProperty (font_face.h, a ScriptPromiseProperty<FontFace,
/// DOMException>) of one face in the main world: the DOM owner resolves it
/// with the face or rejects it with the face's error.
struct ScriptFontFaceLoadedProperty {
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    /// The face's wrapper in the Window's namespace.
    face: HostValue,
    post: WindowTaskPoster,
}

impl FontFaceLoadedPromise for ScriptFontFaceLoadedProperty {
    fn Resolve(&self, _: Rc<DOMFontFace>) {
        let (resolve, face) = (self.resolve.clone(), self.face.clone());
        (self.post)(Box::new(move |runtime| Settle(runtime, resolve, face)));
    }
    fn Reject(&self, error: Rc<FontFaceError>) {
        let reject = self.reject.clone();
        let (name, message) = (error.name, error.message.Utf8());
        (self.post)(Box::new(move |runtime| {
            let exception = NewDOMException(runtime, name, &message);
            Settle(runtime, reject, exception)
        }));
    }
}

/// FontFace::FontStatusPromise (font_face.cc:628-639): the face's loaded
/// property, created once ([SameObject] `loaded`, also load()'s result) and
/// settled at once when the face already finished. `promises` keeps each
/// face's promise by DOM owner identity; `face_value` is the face's wrapper.
pub fn FontStatusPromise(
    runtime: &mut dyn JavaScriptHostRuntime,
    face: &Rc<DOMFontFace>,
    face_value: HostValue,
    promises: &Rc<RefCell<HashMap<u64, HostValue>>>,
    post: WindowTaskPoster,
) -> HostResult {
    let owner = face.Owner().0;
    if let Some(promise) = promises.borrow().get(&owner) {
        return value(promise.clone());
    }
    let capability = match runtime.NewPromiseCapability() {
        Ok(capability) => capability,
        Err(exception) => {
            return HostResult {
                exception: Some(exception),
                ..Default::default()
            }
        }
    };
    let promise = capability.promise.clone();
    promises.borrow_mut().insert(owner, promise.clone());
    let property: Rc<dyn FontFaceLoadedPromise> = Rc::new(ScriptFontFaceLoadedProperty {
        resolve: capability.resolve,
        reject: capability.reject,
        face: face_value,
        post,
    });
    face.FontStatusPromise(move || property);
    value(promise)
}

/// FontFace::load (font_face.cc:641-647): CSSFontFace::Load when the face
/// is unloaded and DidBeginImperativeLoad (the host's Load), then the
/// face's FontStatusPromise.
pub fn Load(
    runtime: &mut dyn JavaScriptHostRuntime,
    host: &dyn FontFaceHost,
    face: &Rc<DOMFontFace>,
    face_value: HostValue,
    promises: &Rc<RefCell<HashMap<u64, HostValue>>>,
    post: WindowTaskPoster,
) -> HostResult {
    host.Load(face);
    FontStatusPromise(runtime, face, face_value, promises, post)
}

/// The ScriptPromiseResolver<IDLSequence<FontFace>> of a
/// FontFaceSet::LoadFontPromiseResolver (font_face_set.h:125-151): resolved
/// with the matched faces (in match order) or rejected with the first
/// failed face's error.
struct ScriptFontFaceArrayPromise {
    resolve: JavaScriptFunction,
    reject: JavaScriptFunction,
    /// The matched faces' wrappers, as the sequence the promise resolves
    /// with.
    faces: HostValue,
    post: WindowTaskPoster,
}

impl FontFaceArrayPromise for ScriptFontFaceArrayPromise {
    fn Resolve(&self, _: &[Rc<DOMFontFace>]) {
        let (resolve, faces) = (self.resolve.clone(), self.faces.clone());
        (self.post)(Box::new(move |runtime| Settle(runtime, resolve, faces)));
    }
    fn Reject(&self, error: Rc<FontFaceError>) {
        let reject = self.reject.clone();
        let (name, message) = (error.name, error.message.Utf8());
        (self.post)(Box::new(move |runtime| {
            let exception = NewDOMException(runtime, name, &message);
            Settle(runtime, reject, exception)
        }));
    }
}

/// FontFaceSet::load's promise (font_face_set.cc:224-229): a new
/// LoadFontPromiseResolver over `faces`, whose LoadFonts starts the
/// unloaded faces (the host's LoadFonts); `faces_value` is the sequence of
/// their wrappers.
pub fn LoadFonts(
    runtime: &mut dyn JavaScriptHostRuntime,
    host: &dyn FontFaceHost,
    faces: Vec<Rc<DOMFontFace>>,
    faces_value: HostValue,
    post: WindowTaskPoster,
) -> HostResult {
    let capability = match runtime.NewPromiseCapability() {
        Ok(capability) => capability,
        Err(exception) => {
            return HostResult {
                exception: Some(exception),
                ..Default::default()
            }
        }
    };
    let promise = capability.promise.clone();
    host.LoadFonts(
        faces,
        Rc::new(ScriptFontFaceArrayPromise {
            resolve: capability.resolve,
            reject: capability.reject,
            faces: faces_value,
            post,
        }),
    );
    value(promise)
}
