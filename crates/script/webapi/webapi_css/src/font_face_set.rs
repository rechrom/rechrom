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
//! The set's faces are the Document's FontFaceSet owner
//! (`dom::font_loading::FontFaceSet`: the CSS-connected faces of its
//! @font-face rules and the faces script added); size / has / add / delete
//! / clear / iteration and check run over it, and load matches its faces
//! and resolves when they finished loading (`font_face`). A membership
//! change reaches the font engine's FontFaceCache through the Page's
//! `FontFaceHost` door.
//!
//! Limits: the loading / loadingdone / loadingerror events are not fired,
//! and check() does not skip families the platform provides
//! (FontSelector::IsPlatformFamilyMatchAvailable).

use std::cell::RefCell;
use std::rc::Rc;

use dom::font_loading::{FontFace as DOMFontFace, FontFaceSet};
use dom::persistent_document::DOMNodeType;
use dom::DOM;
use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostResult, HostValue, JavaScriptFunction,
    JavaScriptHostRuntime,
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

/// The Font FontFaceSetDocument::ResolveFontStyle resolves, as far as
/// FontFaceSet::load / check read it: the FontDescription's family list
/// (each name with whether it is a generic family, FontFamily::
/// FamilyIsGeneric) and its FontSelectionRequest weight and slope.
pub struct ResolvedFont {
    pub families: Vec<(String, bool)>,
    pub weight: f64,
    pub italic: bool,
}

/// FontFaceSetDocument::ResolveFontStyle (font_face_set_document.cc:
/// 173-216): the font string is interpreted as the `font` shorthand
/// (CSSParser::ParseFont, which takes no CSS-wide keyword); an empty or
/// unparsable string resolves no font. The parsed longhands give the
/// family list, weight (bolder / lighter relative to the default normal
/// weight) and style.
pub fn ResolveFontStyle(font: &str) -> Option<ResolvedFont> {
    let trimmed = font.trim();
    if trimmed.is_empty() {
        return None;
    }
    let keyword = trimmed.to_ascii_lowercase();
    if matches!(
        keyword.as_str(),
        "inherit" | "initial" | "unset" | "revert" | "revert-layer" | "default"
    ) {
        return None;
    }
    let style = cssom::CSSInlineStyle::new("");
    let parsed = match style::SetInlineCSSDeclaration(&style, "font", trimmed, "", true)? {
        style::CSSInlineDeclarationMutation::Changed(parsed)
        | style::CSSInlineDeclarationMutation::ChangedIndependent(parsed) => parsed,
        style::CSSInlineDeclarationMutation::Unchanged => return None,
    };
    let families = ParseFamilyList(&style::GetInlineCSSDeclaration(&parsed, "font-family", true));
    let weight = match style::GetInlineCSSDeclaration(&parsed, "font-weight", true)
        .trim()
        .to_ascii_lowercase()
        .as_str()
    {
        "bold" | "bolder" => 700.0,
        "lighter" => 100.0,
        number => number.parse::<f64>().unwrap_or(400.0),
    };
    let slope = style::GetInlineCSSDeclaration(&parsed, "font-style", true).to_ascii_lowercase();
    let italic = slope.starts_with("italic") || slope.starts_with("oblique");
    Some(ResolvedFont {
        families,
        weight,
        italic,
    })
}

/// The serialized font-family list (`"Excalifont", sans-serif`) as family
/// names, each with whether it is a generic family keyword (an unquoted
/// generic name, FontFamily::InferredTypeFor).
fn ParseFamilyList(list: &str) -> Vec<(String, bool)> {
    let mut families = Vec::new();
    let mut chars = list.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace() || *c == ',') {
            chars.next();
        }
        let Some(&first) = chars.peek() else {
            break;
        };
        if first == '"' || first == '\'' {
            chars.next();
            let mut name = String::new();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => {
                        if let Some(escaped) = chars.next() {
                            name.push(escaped);
                        }
                    }
                    c if c == first => break,
                    c => name.push(c),
                }
            }
            families.push((name, false));
        } else {
            let mut name = String::new();
            while let Some(&c) = chars.peek() {
                if c == ',' {
                    break;
                }
                name.push(c);
                chars.next();
            }
            let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
            let generic = matches!(
                name.to_ascii_lowercase().as_str(),
                "serif" | "sans-serif" | "cursive" | "fantasy" | "monospace" | "system-ui"
                    | "math" | "emoji" | "fangsong" | "ui-serif" | "ui-sans-serif"
                    | "ui-monospace" | "ui-rounded" | "-webkit-body" | "-webkit-standard"
            );
            families.push((name, generic));
        }
    }
    families
}

fn UnresolvedFont(font: &str) -> IDLException {
    IDLException::DOM(
        "SyntaxError",
        format!("Could not resolve '{font}' as a font."),
    )
}

/// FontFaceSet::load's matched faces (font_face_set.cc:210-222): for each
/// non-generic family of the resolved font, its CSSSegmentedFontFace's faces
/// whose unicode ranges intersect `text` (FontFaceCache::Get, then
/// CSSSegmentedFontFace::Match).
pub fn MatchFontFaces(
    set: &FontFaceSet,
    font: &ResolvedFont,
    text: &[u16],
) -> Vec<Rc<DOMFontFace>> {
    let mut faces = Vec::new();
    for (family, generic) in &font.families {
        if *generic {
            continue;
        }
        let segmented = set.SegmentedFontFace(family, font.weight, font.italic);
        FontFaceSet::MatchSegmented(&segmented, text, &mut faces);
    }
    faces
}

/// The Document's FontFaceSet (FontFaceSetDocument::From), the DOM owner of
/// its faces.
pub fn DocumentFontFaceSet(document_owner: &RefCell<DOM>) -> Rc<FontFaceSet> {
    document_owner.borrow().GetDocument().FontLoading().FontFaceSet()
}

/// FontFaceSet (font_face_set.cc, font_face_set_document.cc) of the
/// Document node `document` behind the generated `FontFaceSetImpl`
/// (idl/font_face_set.idl, its setlike spelled out).
pub struct FontFaceSetBinding<'s, 'a> {
    pub services: &'s CSSBindingServices<'a>,
    pub document: usize,
}

impl FontFaceSetBinding<'_, '_> {
    fn Set(&self) -> Rc<FontFaceSet> {
        DocumentFontFaceSet(self.services.document_owner)
    }
    fn Face(&self, font: HostObjectRef) -> IDLResult<Rc<DOMFontFace>> {
        self.services.wrappers.FontFaceOf(font.id).ok_or_else(|| {
            IDLException::TypeError("parameter 1 is not of type 'FontFace'.".into())
        })
    }
    /// FontFaceCache::AddFontFace / RemoveFontFace and CSSFontSelector::
    /// FontFaceInvalidated for a membership change (the Page's door).
    fn FontFaceSetChanged(&self) {
        let host = self.services.doors.borrow().font_faces.clone();
        if let Some(host) = host {
            host.FontFaceSetChanged();
        }
    }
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
    // that does not resolve; otherwise false when, for a code point of
    // `text`, a non-generic family's CSSSegmentedFontFace has a face
    // covering it that is not loaded (CSSSegmentedFontFace::CheckFont).
    fn check(&mut self, font: DOMString, text: DOMString) -> IDLResult<bool> {
        let font = font.ToText();
        let Some(resolved) = ResolveFontStyle(&font) else {
            return Err(UnresolvedFont(&font));
        };
        let set = self.Set();
        if !set.InActiveContext() {
            return Ok(false);
        }
        let segmented: Vec<Vec<Rc<DOMFontFace>>> = resolved
            .families
            .iter()
            .filter(|(_, generic)| !generic)
            .map(|(family, _)| set.SegmentedFontFace(family, resolved.weight, resolved.italic))
            .filter(|faces| !faces.is_empty())
            .collect();
        let text = text.ToUnits();
        for c in char::decode_utf16(text.iter().copied()) {
            let c = c.map_or(0xfffd, |c| c as u32);
            if segmented
                .iter()
                .any(|faces| !FontFaceSet::CheckSegmented(faces, c))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
    // FontFaceSet::CreateIterationSource / IterationSource::FetchNextItem
    // (font_face_set.cc:326-354): the CSS-connected faces, then the
    // non-CSS-connected ones, in insertion order.
    fn iterationItem(&mut self, index: u32) -> IDLResult<Option<HostObjectRef>> {
        let set = self.Set();
        if !set.InActiveContext() {
            return Ok(None);
        }
        Ok(set
            .Snapshot()
            .get(index as usize)
            .map(|face| self.services.wrappers.FontFace(face)))
    }
    // FontFaceSet::size (font_face_set.cc:148-153).
    fn size(&self) -> IDLResult<u32> {
        let set = self.Set();
        Ok(if set.InActiveContext() {
            set.Size()
        } else {
            set.NonCSSConnected().len()
        } as u32)
    }
    // FontFaceSet::hasForBinding (font_face_set.cc:126-135).
    fn has(&mut self, font: HostObjectRef) -> IDLResult<bool> {
        let face = self.Face(font)?;
        let set = self.Set();
        Ok(set.InActiveContext() && set.Has(&face))
    }
    // FontFaceSet::addForBinding (font_face_set.cc:62-84): a face that is
    // not yet a member joins the non-CSS-connected faces (and the loading
    // fonts while it loads), then the FontFaceCache and its invalidation.
    // Returns the set.
    fn add(&mut self, font: HostObjectRef) -> IDLResult<HostObjectRef> {
        let face = self.Face(font)?;
        let set = self.Set();
        if set.InActiveContext() && set.Add(face) {
            self.FontFaceSetChanged();
        }
        let document = self
            .services
            .document_owner
            .borrow()
            .GetDocument()
            .Node(self.document)
            .Id();
        self.services
            .wrappers
            .FontFaceSet(document)
            .ok_or_else(|| IDLException::TypeError("Illegal invocation".into()))
    }
    // FontFaceSet::deleteForBinding (font_face_set.cc:103-124): only a
    // non-CSS-connected face is removed.
    fn delete(&mut self, font: HostObjectRef) -> IDLResult<bool> {
        let face = self.Face(font)?;
        let set = self.Set();
        if !set.InActiveContext() || !set.Delete(&face) {
            return Ok(false);
        }
        self.FontFaceSetChanged();
        Ok(true)
    }
    // FontFaceSet::clearForBinding (font_face_set.cc:86-101).
    fn clear(&mut self) -> IDLResult<()> {
        let set = self.Set();
        if !set.InActiveContext() || set.NonCSSConnected().is_empty() {
            return Ok(());
        }
        set.Clear();
        self.FontFaceSetChanged();
        Ok(())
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
