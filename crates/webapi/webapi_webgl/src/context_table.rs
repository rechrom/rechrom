//! The realm's WebGL context wrappers (Blink HTMLCanvasElement::context_ for
//! WebGL contexts and their V8 wrapper identity). Moved from the
//! `webgl_contexts` / `canvas_webgl_ids` / `webgl_canvas_ids` /
//! `canvas_elements` / `next_webgl_id` members of
//! crates/webapi/webapi/src/dom_bindings.rs `DOMJavaScriptBindings`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use javascript::javascript_runtime::{HostObjectId, HostObjectRef, HostResult, HostValue, JavaScriptNull};
use webapi_bindings::host_result::value;

/// True when getContext('webgl' / 'webgl2') may create a context. The
/// intentionally incomplete triangle-only slice stays behind the
/// `webgl_vertical_slice` feature so standards feature detection does not
/// succeed.
pub const WEBGL_CONTEXTS_EXPOSED: bool = cfg!(feature = "webgl_vertical_slice");

pub struct WebGLContexts {
    // Context registration aliases the canonical DOM element state.
    canvas_elements: RefCell<HashMap<HostObjectId, Rc<RefCell<canvas::HTMLCanvasElementState>>>>,
    webgl_contexts: RefCell<HashMap<HostObjectId, webgl::WebGLRenderingContextState>>,
    canvas_webgl_ids: RefCell<HashMap<HostObjectId, HostObjectId>>,
    webgl_canvas_ids: RefCell<HashMap<HostObjectId, HostObjectId>>,
    next_webgl_id: Cell<HostObjectId>,
}

impl Default for WebGLContexts {
    fn default() -> Self {
        Self::new()
    }
}

impl WebGLContexts {
    pub fn new() -> Self {
        Self {
            canvas_elements: RefCell::new(HashMap::new()),
            webgl_contexts: RefCell::new(HashMap::new()),
            canvas_webgl_ids: RefCell::new(HashMap::new()),
            webgl_canvas_ids: RefCell::new(HashMap::new()),
            next_webgl_id: Cell::new(1 << 60),
        }
    }

    /// The context whose wrapper id is `id`.
    pub fn Context(&self, id: HostObjectId) -> Option<webgl::WebGLRenderingContextState> {
        self.webgl_contexts.borrow().get(&id).cloned()
    }

    pub fn Contains(&self, id: HostObjectId) -> bool {
        self.webgl_contexts.borrow().contains_key(&id)
    }

    /// The canvas element (DOM node id) that owns context `context_id`.
    pub fn CanvasFor(&self, context_id: HostObjectId) -> Option<HostObjectId> {
        self.webgl_canvas_ids.borrow().get(&context_id).copied()
    }

    /// The interface whose prototype a context wrapper uses.
    pub fn InterfaceName(&self, id: HostObjectId) -> Option<&'static str> {
        if !self.webgl_contexts.borrow().contains_key(&id) {
            return None;
        }
        Some(
            self.webgl_contexts
                .borrow()
                .get(&id)
                .map(webgl::WebGLRenderingContextState::ContextType)
                .map_or("WebGLRenderingContext", |kind| match kind {
                    canvas::CanvasContextType::WebGL2 => "WebGL2RenderingContext",
                    _ => "WebGLRenderingContext",
                }),
        )
    }

    /// getContext()'s WebGL branch (html_canvas_element.cc
    /// GetCanvasRenderingContext): the canvas's existing context when the
    /// family matches (null otherwise), else a new context from
    /// `webgl::WebGLContextFactory`. `canvas_owner` is called only when a
    /// new context is created.
    pub fn GetContext(
        &self,
        canvas: HostObjectId,
        canvas_owner: impl FnOnce() -> Rc<RefCell<canvas::HTMLCanvasElementState>>,
        context_id: &str,
        context_type: canvas::CanvasContextType,
        attributes: canvas::CanvasContextCreationAttributesCore,
    ) -> HostResult {
        if !WEBGL_CONTEXTS_EXPOSED {
            // Do not make standards feature detection succeed for
            // the intentionally incomplete triangle-only slice.
            return value(HostValue::Null(JavaScriptNull));
        }
        if let Some(id) = self.canvas_webgl_ids.borrow().get(&canvas).copied() {
            let same_family = self
                .webgl_contexts
                .borrow()
                .get(&id)
                .is_some_and(|context| context.ContextType() == context_type);
            return if same_family {
                value(HostValue::Object(HostObjectRef { id }))
            } else {
                value(HostValue::Null(JavaScriptNull))
            };
        }
        let mut factory = webgl::WebGLContextFactory::default();
        let canvas_owner = canvas_owner();
        let created = canvas_owner
            .borrow_mut()
            .GetCanvasRenderingContext(&mut factory, context_id, attributes)
            .is_some();
        let Some(context) = created.then(|| factory.TakeCreated()).flatten() else {
            return value(HostValue::Null(JavaScriptNull));
        };
        self.canvas_elements
            .borrow_mut()
            .insert(canvas, canvas_owner);
        let id = self.next_webgl_id.get();
        self.next_webgl_id.set(id + 1);
        self.webgl_contexts.borrow_mut().insert(id, context);
        self.canvas_webgl_ids.borrow_mut().insert(canvas, id);
        self.webgl_canvas_ids.borrow_mut().insert(id, canvas);
        value(HostValue::Object(HostObjectRef { id }))
    }
}
