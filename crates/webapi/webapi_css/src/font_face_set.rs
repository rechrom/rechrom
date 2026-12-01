//! FontFaceSet (Chromium core/css/font_face_set.cc and
//! font_face_set_document.cc at 6c1d401f): document.fonts' status, check,
//! load and ready. Loading state comes from the connected resource loader
//! through `doors::ReadFontLoading` (FontFaceSet::is_loading_: a
//! CSS-connected face still loading).
//!
//! The ready promise is the Document's [`FontFaceSetDocument`]
//! (FontFaceSet::ready_, a ScriptPromiseProperty): pending until the
//! post-layout signal finds no font loading. The Page calls
//! `WebApiEngine::FontFaceSetDidLayout` from its post-layout tasks
//! (LocalFrameView::PerformPostLayoutTasks -> FontFaceSetDocument::
//! DidLayout, local_frame_view.cc:1894-1920); [`FontFaceSetDocument::
//! DidLayout`] answers whether a FontLoading task must run
//! FireDoneEventIfPossible, which resolves the promise
//! ([`FontFaceSetDocument::FireDoneEvent`]).
//!
//! Limits: no FontFace objects are exposed (the faces live in the font
//! engine, which the area does not reach), so check() answers true for a
//! parsable font and load() resolves with an empty sequence; the
//! loading / loadingdone / loadingerror events are not fired.

use std::cell::RefCell;

use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{
    HostObjectId, HostResult, HostValue, JavaScriptFunction, JavaScriptHostRuntime,
};
use webapi_bindings::host_result::{type_error, value};

use webapi_bindings::idl::{DOMString, IDLException, IDLResult};

use crate::bindings::CSSBindingServices;
use crate::doors::ReadFontLoading;
use crate::idl::{FontFaceSetImpl, FontFaceSetLoadStatus};

/// FontFaceSet::status on the receiver Document: "loading" while the
/// loader still has selected-face work, otherwise "loaded".
pub fn Status(
    document_owner: &RefCell<DOM>,
    receiver: HostObjectId,
    arguments: &[HostValue],
    read_font_loading: Option<&mut ReadFontLoading>,
) -> HostResult {
    let is_document = {
        let owner = document_owner.borrow();
        let document = owner.GetDocument();
        document
            .FindNodeById(receiver)
            .is_some_and(|index| document.Node(index).Type() == DOMNodeType::kDocument)
    };
    if !is_document || !arguments.is_empty() {
        return type_error("Illegal invocation");
    }
    value(HostValue::String(
        if IsLoading(read_font_loading) { "loading" } else { "loaded" }.into(),
    ))
}

/// FontFaceSet::status's question: does the connected loader still have
/// selected-face transport or decode work?
pub fn IsLoading(read_font_loading: Option<&mut ReadFontLoading>) -> bool {
    read_font_loading.is_some_and(|read| read())
}

/// FontFaceSetDocument::ResolveFontStyle (font_face_set_document.cc:
/// 173-216): the font string is interpreted as the `font` shorthand
/// (CSSParser::ParseFont, which takes no CSS-wide keyword); an empty or
/// unparsable string resolves no font.
pub fn ResolveFontStyle(font: &str) -> bool {
    let trimmed = font.trim();
    if trimmed.is_empty() {
        return false;
    }
    let keyword = trimmed.to_ascii_lowercase();
    if matches!(
        keyword.as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "default"
    ) {
        return false;
    }
    style::CSSSupportsPropertyValue("font", trimmed)
}

fn UnresolvedFont(font: &str) -> IDLException {
    IDLException::DOM(
        "SyntaxError",
        format!("Could not resolve '{font}' as a font."),
    )
}

/// FontFaceSet (font_face_set.cc, font_face_set_document.cc) of the
/// Document node `document` behind the generated `FontFaceSetImpl`
/// (idl/font_face_set.idl subset).
pub struct FontFaceSetBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub document: usize,
}

impl FontFaceSetImpl for FontFaceSetBinding<'_, '_> {
    // FontFaceSet::status (font_face_set.cc:56-60): "loading" while the
    // loader has selected-face work.
    fn status(&self) -> IDLResult<FontFaceSetLoadStatus> {
        let mut doors = self.services.doors.borrow_mut();
        Ok(if IsLoading(doors.read_font_loading.as_deref_mut()) {
            FontFaceSetLoadStatus::Loading
        } else {
            FontFaceSetLoadStatus::Loaded
        })
    }
    // FontFaceSet::check (font_face_set.cc:232-270): SyntaxError for a font
    // that does not resolve; with no FontFaceCache reachable here, every
    // family is treated as available (CSSSegmentedFontFace::CheckFont of no
    // face).
    fn check(&mut self, font: DOMString, _text: DOMString) -> IDLResult<bool> {
        let font = font.ToText();
        if !ResolveFontStyle(&font) {
            return Err(UnresolvedFont(&font));
        }
        Ok(true)
    }
    // FontFaceSet::load (font_face_set.cc:193-230): a font that does not
    // resolve rejects with SyntaxError; otherwise the matched faces (none
    // reachable here) resolve the LoadFontPromiseResolver at once. The
    // sequence is returned; the facade settles the promise.
    fn load(&mut self, font: DOMString, _text: DOMString) -> IDLResult<HostValue> {
        let font = font.ToText();
        if !ResolveFontStyle(&font) {
            return Err(UnresolvedFont(&font));
        }
        Ok(HostValue::Array(Vec::new()))
    }
}

/// FontFaceSet::ready_ (a ScriptPromiseProperty<FontFaceSet>) of one
/// Document.
enum ReadyProperty {
    /// kPending; its promise once script read it.
    Pending(Option<(HostValue, JavaScriptFunction)>),
    /// kResolved; its promise once script read it.
    Resolved(Option<HostValue>),
}

/// FontFaceSetDocument: the Document's FontFaceSet ready state.
pub struct FontFaceSetDocument {
    ready: RefCell<ReadyProperty>,
    /// FontFaceSet::HandlePendingEventsAndPromisesSoon's posted task
    /// (font_face_set.cc:27-37): one at a time.
    task_posted: std::cell::Cell<bool>,
}

impl Default for FontFaceSetDocument {
    /// FontFaceSet::FontFaceSet: ready_ starts pending.
    fn default() -> Self {
        Self {
            ready: RefCell::new(ReadyProperty::Pending(None)),
            task_posted: std::cell::Cell::new(false),
        }
    }
}

impl FontFaceSetDocument {
    /// FontFaceSetDocument::ready (font_face_set_document.cc:127-137): the
    /// ready property's promise. A resolved property whose fonts started
    /// loading again is reset (FontFaceSet::AddToLoadingFonts,
    /// font_face_set.cc:161-172). `fonts` is the FontFaceSet wrapper the
    /// promise resolves with.
    pub fn Ready(
        &self,
        loading: bool,
        fonts: &HostValue,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) -> HostResult {
        let mut ready = self.ready.borrow_mut();
        if loading && matches!(*ready, ReadyProperty::Resolved(_)) {
            *ready = ReadyProperty::Pending(None);
        }
        match &mut *ready {
            ReadyProperty::Pending(Some((promise, _))) | ReadyProperty::Resolved(Some(promise)) => {
                value(promise.clone())
            }
            ReadyProperty::Pending(slot @ None) => match runtime.NewPromiseCapability() {
                Ok(capability) => {
                    let promise = capability.promise.clone();
                    *slot = Some((capability.promise, capability.resolve));
                    value(promise)
                }
                Err(exception) => HostResult {
                    exception: Some(exception),
                    ..Default::default()
                },
            },
            ReadyProperty::Resolved(slot @ None) => {
                let result = runtime.PromiseResolve(fonts);
                if result.thrown.is_none() && result.exception.is_none() {
                    *slot = Some(result.value.clone());
                }
                result
            }
        }
    }

    /// FontFaceSetDocument::DidLayout (font_face_set_document.cc:78-87)
    /// with FontFaceSet::ShouldSignalReady (font_face_set.cc:300-305): true
    /// when a FontLoading task should run FireDoneEventIfPossible (no font
    /// is loading and the ready property is pending).
    pub fn DidLayout(&self, loading: bool) -> bool {
        let signal = !loading
            && !self.task_posted.get()
            && matches!(*self.ready.borrow(), ReadyProperty::Pending(_));
        if signal {
            self.task_posted.set(true);
        }
        signal
    }

    /// FontFaceSetDocument::FireDoneEventIfPossible -> FontFaceSet::
    /// FireDoneEvent (font_face_set_document.cc:147-171, font_face_set.cc:
    /// 272-298): when no font is loading, the pending ready property
    /// resolves with the FontFaceSet (`fonts`).
    pub fn FireDoneEvent(
        &self,
        loading: bool,
        fonts: &HostValue,
        runtime: &mut dyn JavaScriptHostRuntime,
    ) {
        self.task_posted.set(false);
        if loading {
            return;
        }
        let resolve = {
            let mut ready = self.ready.borrow_mut();
            let ReadyProperty::Pending(pending) = &mut *ready else {
                return;
            };
            let pending = pending.take();
            *ready = ReadyProperty::Resolved(pending.as_ref().map(|(promise, _)| promise.clone()));
            pending.map(|(_, resolve)| resolve)
        };
        if let Some(resolve) = resolve {
            let _ = runtime.CallValue(
                &HostValue::JavaScriptFunction(resolve),
                &HostValue::default(),
                &[fonts.clone()],
            );
        }
    }
}
