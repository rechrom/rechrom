//! Event handler content attributes (`<button onclick="...">`, `<body
//! onload>`, `<img onerror>`): Blink's JSEventHandlerForContentAttribute
//! (bindings/core/v8/js_event_handler_for_content_attribute.cc) and the
//! attribute -> event name tables of HTMLElement::ParseAttribute
//! (core/html/html_element.cc:490-718, 945-961) and
//! HTMLBodyElement::ParseAttribute (core/html/html_body_element.cc:116-223).
//!
//! The DOM records each `on*` attribute change
//! (`dom::attribute_lifecycle::EventHandlerAttributeChange`); the Window's
//! bindings turn it into an attribute event listener whose callback is a
//! [`ContentAttributeHandler`]: the uncompiled body, compiled lazily the
//! first time the listener is invoked or the IDL `onfoo` attribute is read
//! (JSEventHandlerForContentAttribute::GetListenerObject, cc:55-66), with
//! the scope chain document -> form owner -> element (cc:200-216).
//!
//! V8 compiles the body with v8::ScriptCompiler::CompileFunction and the
//! scope objects as context extensions (cc:229-231). The QuickJS runtime has
//! no CompileFunction with context extensions, so the realm-original
//! `Function` constructor (captured by the bootstrap before author script
//! runs, `__compileEventHandler` in webapi_bindings idl_runtime.js) compiles
//! a sloppy-mode outer function `with(this[0])with(this[1])with(this[2])
//! return function(<parameters>){<body>}` called with the three scope
//! objects as its receiver: nested object environment records, innermost
//! the element, exactly the environments FunctionCreate receives in the
//! HTML spec's "getting the current value of the event handler" step 10
//! (which V8's context extensions implement as with-contexts, honouring
//! @@unscopables). `this` names the scopes without adding an identifier to
//! the handler's scope chain. Unlike CompileFunction, QuickJS's Function
//! constructor concatenates the body into source text, so a body that is
//! not a FunctionBody on its own (unbalanced braces) can escape the
//! function; such markup is a syntax error in Chromium.
use std::cell::{Cell, RefCell};
use std::rc::Weak;

use javascript::javascript_runtime::{
    HostObjectId, HostObjectRef, HostValue, JavaScriptExceptionKind, JavaScriptFunction,
    JavaScriptHostRuntime, JavaScriptNull,
};

use crate::event_listeners::ListenerCallback;

/// JSEventHandler::HandlerType (js_event_handler.h).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandlerType {
    kEventHandler,
    kOnErrorEventHandler,
    kOnBeforeUnloadEventHandler,
}

/// HTMLElement::EventNameForAttributeName (html_element.cc:855-861): the
/// event of an event handler content attribute of an HTML element (and of
/// an SVG element, svg_element.cc:508-515), from the AttributeTriggers
/// table (html_element.cc:490-718).
pub fn EventNameForAttributeName(name: &str) -> Option<&'static str> {
    Some(match name {
        "onabort" => "abort",
        "onanimationcancel" => "animationcancel",
        "onanimationend" => "animationend",
        "onanimationiteration" => "animationiteration",
        "onanimationstart" => "animationstart",
        "onauxclick" => "auxclick",
        "onbeforecopy" => "beforecopy",
        "onbeforecut" => "beforecut",
        "onbeforefilter" => "beforefilter",
        "onbeforeinput" => "beforeinput",
        "onbeforepaste" => "beforepaste",
        "onbeforetoggle" => "beforetoggle",
        "onblur" => "blur",
        "oncancel" => "cancel",
        "oncanplay" => "canplay",
        "oncanplaythrough" => "canplaythrough",
        "onchange" => "change",
        "onclick" => "click",
        "onclose" => "close",
        "oncommand" => "command",
        "oncontentvisibilityautostatechange" => "contentvisibilityautostatechange",
        "oncontextlost" => "contextlost",
        "oncontextmenu" => "contextmenu",
        "oncontextrestored" => "contextrestored",
        "oncopy" => "copy",
        "oncuechange" => "cuechange",
        "oncut" => "cut",
        "ondblclick" => "dblclick",
        "ondrag" => "drag",
        "ondragend" => "dragend",
        "ondragenter" => "dragenter",
        "ondragleave" => "dragleave",
        "ondragover" => "dragover",
        "ondragstart" => "dragstart",
        "ondrop" => "drop",
        "ondurationchange" => "durationchange",
        "onemptied" => "emptied",
        "onended" => "ended",
        "onerror" => "error",
        "onfocus" => "focus",
        "onfocusin" => "focusin",
        "onfocusout" => "focusout",
        "onformdata" => "formdata",
        "ongotpointercapture" => "gotpointercapture",
        "oninput" => "input",
        "oninstallresult" => "installresult",
        "oninvalid" => "invalid",
        "onkeydown" => "keydown",
        "onkeypress" => "keypress",
        "onkeyup" => "keyup",
        "onload" => "load",
        "onloadeddata" => "loadeddata",
        "onloadedmetadata" => "loadedmetadata",
        "onloadstart" => "loadstart",
        "onlostpointercapture" => "lostpointercapture",
        "onmousedown" => "mousedown",
        "onmouseenter" => "mouseenter",
        "onmouseleave" => "mouseleave",
        "onmousemove" => "mousemove",
        "onmouseout" => "mouseout",
        "onmouseover" => "mouseover",
        "onmouseup" => "mouseup",
        "onmousewheel" => "mousewheel",
        "onpaste" => "paste",
        "onpause" => "pause",
        "onplay" => "play",
        "onplaying" => "playing",
        "onpointercancel" => "pointercancel",
        "onpointerdown" => "pointerdown",
        "onpointerenter" => "pointerenter",
        "onpointerleave" => "pointerleave",
        "onpointermove" => "pointermove",
        "onpointerout" => "pointerout",
        "onpointerover" => "pointerover",
        "onpointerrawupdate" => "pointerrawupdate",
        "onpointerup" => "pointerup",
        "onprogress" => "progress",
        "onpromptaction" => "promptaction",
        "onpromptdismiss" => "promptdismiss",
        "onratechange" => "ratechange",
        "onreset" => "reset",
        "onresize" => "resize",
        "onscroll" => "scroll",
        "onscrollend" => "scrollend",
        "onseeked" => "seeked",
        "onseeking" => "seeking",
        "onsecuritypolicyviolation" => "securitypolicyviolation",
        "onselect" => "select",
        "onselectionchange" => "selectionchange",
        "onselectstart" => "selectstart",
        "onslotchange" => "slotchange",
        "onscrollsnapchange" => "scrollsnapchange",
        "onscrollsnapchanging" => "scrollsnapchanging",
        "onstalled" => "stalled",
        "onstream" => "stream",
        "onsubmit" => "submit",
        "onsuspend" => "suspend",
        "ontimeupdate" => "timeupdate",
        "ontoggle" => "toggle",
        "ontouchcancel" => "touchcancel",
        "ontouchend" => "touchend",
        "ontouchmove" => "touchmove",
        "ontouchstart" => "touchstart",
        // html_element.cc:695-696: kOntransitionendAttr ->
        // event_type_names::kWebkitTransitionEnd.
        "ontransitionend" => "webkitTransitionEnd",
        "onvalidationstatuschange" => "validationstatuschange",
        "onvolumechange" => "volumechange",
        "onwaiting" => "waiting",
        "onwebkitanimationend" => "webkitAnimationEnd",
        "onwebkitanimationiteration" => "webkitAnimationIteration",
        "onwebkitanimationstart" => "webkitAnimationStart",
        "onwebkitfullscreenchange" => "webkitfullscreenchange",
        "onwebkitfullscreenerror" => "webkitfullscreenerror",
        "onwebkittransitionend" => "webkitTransitionEnd",
        "onwheel" => "wheel",
        "onlocation" => "location",
        _ => return None,
    })
}

/// Where an HTMLBodyElement (or HTMLFrameSetElement) content attribute's
/// listener lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyAttributeTarget {
    /// Document::SetWindowAttributeEventListener: the Window's attribute
    /// listener for this event.
    Window(&'static str, HandlerType),
    /// Document::SetAttributeEventListener (onselectionchange,
    /// html_body_element.cc:194-200).
    Document(&'static str),
}

/// HTMLBodyElement::ParseAttribute's Window-reflecting body element event
/// handlers (html_body_element.cc:116-223; the RuntimeEnabledFeatures
/// OrientationEvent and TimeZoneChangeEvent branches are off in Rechrom's
/// configuration). HTMLFrameSetElement::ParseAttribute forwards the same
/// Window handler set; Rechrom uses this one table for both. `None`: the
/// attribute is an ordinary HTMLElement::ParseAttribute one.
pub fn BodyEventNameForAttributeName(name: &str) -> Option<BodyAttributeTarget> {
    use BodyAttributeTarget::{Document, Window};
    use HandlerType::{kEventHandler, kOnBeforeUnloadEventHandler, kOnErrorEventHandler};
    Some(match name {
        "onafterprint" => Window("afterprint", kEventHandler),
        "onbeforeprint" => Window("beforeprint", kEventHandler),
        "onload" => Window("load", kEventHandler),
        "onbeforeunload" => Window("beforeunload", kOnBeforeUnloadEventHandler),
        "onunload" => Window("unload", kEventHandler),
        "onpagehide" => Window("pagehide", kEventHandler),
        "onpageshow" => Window("pageshow", kEventHandler),
        "onpopstate" => Window("popstate", kEventHandler),
        "onblur" => Window("blur", kEventHandler),
        "onerror" => Window("error", kOnErrorEventHandler),
        "onfocus" => Window("focus", kEventHandler),
        "onhashchange" => Window("hashchange", kEventHandler),
        "onmessage" => Window("message", kEventHandler),
        "onmessageerror" => Window("messageerror", kEventHandler),
        "onresize" => Window("resize", kEventHandler),
        "onscroll" => Window("scroll", kEventHandler),
        "onselectionchange" => Document("selectionchange"),
        "onstorage" => Window("storage", kEventHandler),
        "ononline" => Window("online", kEventHandler),
        "onoffline" => Window("offline", kEventHandler),
        "onlanguagechange" => Window("languagechange", kEventHandler),
        _ => return None,
    })
}

/// The objects JSEventHandlerForContentAttribute::GetCompiledHandler puts on
/// the compiled function's scope chain (cc:98-123, 139-154, 200-216) and
/// the facts that select its parameter list (cc:182-198).
#[derive(Clone, Debug, Default)]
pub struct ContentAttributeScope {
    /// The element's node document (only when the target is an element).
    pub document: Option<HostObjectId>,
    /// HTMLElement::formOwner().
    pub form_owner: Option<HostObjectId>,
    /// The target element.
    pub element: Option<HostObjectId>,
    /// The element is an SVGElement: the parameter is named `evt`.
    pub svg: bool,
    /// The handler belongs to the Window (directly, or through a body /
    /// frameset element): an onerror handler takes five arguments.
    pub window: bool,
}

// Kept: JSEventHandlerForContentAttribute's view of the event target's
// realm (ToV8Context, the element's document and form owner, the realm's
// traced callback storage), impl in webapi (dom_bindings::
// event_handler_attributes).
pub trait ContentAttributeRealm {
    /// The bootstrap's realm-original compiler (`__compileEventHandler`).
    fn Compiler(&self) -> Option<JavaScriptFunction>;
    /// The scope of `target`; `None` once its context is gone.
    fn Scope(&self, target: HostObjectId) -> Option<ContentAttributeScope>;
    /// JSEventHandler::SetCompiledHandler: retain the compiled function as
    /// the listener's callback (traced by the bindings' host graph for a
    /// node target, as an IDL-set handler is).
    fn RetainCompiledHandler(
        &self,
        target: HostObjectId,
        slot: u64,
        function: &JavaScriptFunction,
    ) -> ListenerCallback;
}

/// JSEventHandlerForContentAttribute: an internal raw uncompiled handler
/// until its first use.
pub struct ContentAttributeHandler {
    function_name: String,
    script_body: dom::persistent_document::SharedUTF16,
    handler_type: HandlerType,
    did_compile: Cell<bool>,
    compiled: RefCell<Option<ListenerCallback>>,
    realm: Weak<dyn ContentAttributeRealm>,
}

impl ContentAttributeHandler {
    /// JSEventHandlerForContentAttribute::Create / constructor (cc:20-53).
    pub fn new(
        function_name: String,
        script_body: dom::persistent_document::SharedUTF16,
        handler_type: HandlerType,
        realm: Weak<dyn ContentAttributeRealm>,
    ) -> Self {
        Self {
            function_name,
            script_body,
            handler_type,
            did_compile: Cell::new(false),
            compiled: RefCell::new(None),
            realm,
        }
    }
    pub fn Type(&self) -> HandlerType {
        self.handler_type
    }
    /// JSEventHandler::HasCompiledHandler.
    pub fn HasCompiledHandler(&self) -> bool {
        self.compiled.borrow().is_some()
    }
    /// Whether GetListenerObject must still compile (cc:57-65).
    pub fn NeedsCompile(&self) -> bool {
        !self.HasCompiledHandler() && !self.did_compile.get()
    }
    pub(crate) fn Compiled(&self) -> Option<ListenerCallback> {
        self.compiled.borrow().clone()
    }

    /// JSEventHandlerForContentAttribute::GetCompiledHandler (cc:70-258),
    /// run once: on failure (no context, a syntax error, reported through
    /// `report`) the handler stays null.
    pub fn GetCompiledHandler(
        &self,
        target: HostObjectId,
        slot: u64,
        runtime: &mut dyn JavaScriptHostRuntime,
        report: &mut dyn FnMut(&mut dyn JavaScriptHostRuntime, &HostValue),
    ) {
        if !self.NeedsCompile() {
            return;
        }
        self.did_compile.set(true);
        let Some(realm) = self.realm.upgrade() else {
            return;
        };
        let (Some(compiler), Some(scope)) = (realm.Compiler(), realm.Scope(target)) else {
            return;
        };
        // cc:182-198: SVG names the event parameter `evt`; a Window onerror
        // handler takes (event, source, lineno, colno, error).
        let event = if scope.svg { "evt" } else { "event" };
        let parameters = if self.handler_type == HandlerType::kOnErrorEventHandler && scope.window
        {
            format!("{event},source,lineno,colno,error")
        } else {
            event.to_owned()
        };
        let object = |id: Option<HostObjectId>| {
            id.map_or(HostValue::Null(JavaScriptNull), |id| {
                HostValue::Object(HostObjectRef { id })
            })
        };
        let result = runtime.CallValue(
            &HostValue::JavaScriptFunction(compiler),
            &HostValue::Object(HostObjectRef { id: 0 }),
            &[
                HostValue::String(self.function_name.clone()),
                HostValue::String(parameters),
                HostValue::String16(std::rc::Rc::from(self.script_body.as_ref())),
                object(scope.document),
                object(scope.form_owner),
                object(scope.element),
            ],
        );
        // cc:233-242: a body that does not parse reports its error and
        // leaves the handler null.
        if let Some(error) = result.thrown {
            report(runtime, &error);
            return;
        }
        if let Some(error) = result.exception {
            let error = runtime.NewError(JavaScriptExceptionKind::kRuntimeError, &error.message);
            report(runtime, &error);
            return;
        }
        // cc:251-255: SetCompiledHandler. The compiler's result comes back as
        // a script value (`CallValue`), not a function handle.
        if let Some(function) = runtime.CallableFunction(&result.value) {
            *self.compiled.borrow_mut() = Some(realm.RetainCompiledHandler(target, slot, &function));
        }
    }
}
