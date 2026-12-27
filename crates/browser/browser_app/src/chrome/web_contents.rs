//! Private WebIDL surface of the browser Page. Only the active content
//! element has a command target. Neither surface ids nor tab ids enter JS.
use crate::{engine::Viewport, page_presentation::Document, page_runtime::Event};
use browser::page::Page;
use interaction::input_events::Offset;
use javascript::javascript_runtime::{
    HostObjectRef, HostResult, HostValue, JavaScriptExceptionKind, JavaScriptHostRuntime,
    JavaScriptNativeFunction,
};
use std::{cell::Cell, io, rc::Rc, sync::Arc};
use webapi_bindings::idl::{DOMString, IDLOperation, IDLResult};

mod idl {
    include!(concat!(env!("OUT_DIR"), "/webidl.rs"));
}

#[derive(Clone)]
pub(crate) enum Command {
    Navigate(String),
    Back,
    Forward,
    Reload,
    Stop,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Target {
    pub document: Document,
    pub loading: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Geometry {
    pub viewport: Viewport,
    pub origin: Offset,
}

pub(crate) struct WebContentsElement {
    element: dom::Element,
    target: Cell<Target>,
    surface: Cell<Option<viz::adapter::SurfaceId>>,
    events: Arc<dyn Fn(Document, Event) + Send + Sync>,
}

impl WebContentsElement {
    /// Read the same untransformed box as the remote layer, even before the
    /// first child Surface exists. Only the main slot sizes a tab.
    pub fn geometry(page: &Page, scale: f64) -> Option<Geometry> {
        let element = crate::page_dom::find_web_contents(page, "content")?;
        let _lease = page.LeaseLayoutDocument();
        let layout = page.GetLayoutEngine();
        let node = layout.Query().Output()?.Node(element.Id())?;
        let size = node.PixelSnappedBorderBoxSize()?;
        let bounds = node.HTMLBoundingClientRectNoLifecycleUpdate(scale as f32);
        let origin = Offset {
            x: bounds.x().into(),
            y: bounds.y().into(),
        };
        let viewport = Viewport {
            width: size.width().try_into().ok()?,
            height: size.height().try_into().ok()?,
            scale,
            toolbar_height: 0,
            toolbar_at_bottom: false,
        };
        viewport.valid().then_some(Geometry { viewport, origin })
    }

    pub fn binding(&self) -> Option<(u64, viz::adapter::SurfaceId)> {
        Some((self.element.Id(), self.surface.get()?))
    }

    pub fn install(
        page: &mut Page,
        element: dom::Element,
        target: Target,
        events: Arc<dyn Fn(Document, Event) + Send + Sync>,
    ) -> io::Result<Rc<Self>> {
        let contents = Rc::new(Self {
            element,
            target: Cell::new(target),
            surface: Cell::new(None),
            events,
        });
        let methods = idl::HTMLWebContentsElement_INTERFACE
            .members
            .iter()
            .map(|member| {
                let method = Method {
                    contents: contents.clone(),
                    member: member.dispatch_name,
                };
                (
                    member.name,
                    Rc::new(method) as Rc<dyn JavaScriptNativeFunction>,
                )
            });
        page.InstallMainWorldBindings(
            include_str!("web_contents.js"),
            "browser://controls",
            methods,
        )?;
        Ok(contents)
    }

    pub fn update(
        &self,
        page: &mut Page,
        target: Target,
        surface: Option<viz::adapter::SurfaceId>,
    ) -> io::Result<()> {
        if self.surface.get() != surface {
            page.SetEmbeddedSurface(self.element, surface)?;
            self.surface.set(surface);
        }
        self.target.set(target);
        Ok(())
    }

    fn send(&self, command: Command) -> IDLResult<()> {
        (self.events)(
            crate::browser_host::TOOLBAR,
            Event::WebContents(self.target.get().document, command),
        );
        Ok(())
    }
}

impl idl::HTMLWebContentsElementImpl for &WebContentsElement {
    fn navigate(&mut self, url: DOMString) -> IDLResult<()> {
        self.send(Command::Navigate(match url {
            DOMString::Text(text) => text,
            DOMString::Units(units) => String::from_utf16_lossy(&units),
        }))
    }
    fn goBack(&mut self) -> IDLResult<()> {
        self.send(Command::Back)
    }
    fn goForward(&mut self) -> IDLResult<()> {
        self.send(Command::Forward)
    }
    fn reload(&mut self) -> IDLResult<()> {
        self.send(Command::Reload)
    }
    fn stop(&mut self) -> IDLResult<()> {
        self.send(Command::Stop)
    }
    fn isLoading(&mut self) -> IDLResult<bool> {
        Ok(self.target.get().loading)
    }
}

struct Method {
    contents: Rc<WebContentsElement>,
    member: &'static str,
}

impl JavaScriptNativeFunction for Method {
    fn Call(
        &self,
        runtime: &mut dyn JavaScriptHostRuntime,
        receiver: &HostValue,
        arguments: &[HostValue],
    ) -> HostResult {
        let expected = HostValue::Object(HostObjectRef {
            id: self.contents.element.Id(),
        });
        if !runtime.IsSameObject(receiver, &expected) {
            return HostResult::Failure(JavaScriptExceptionKind::kTypeError, "Illegal invocation");
        }
        let args: Vec<_> = arguments
            .iter()
            .map(|value| runtime.HostArgument(value))
            .collect();
        idl::DispatchHTMLWebContentsElement(
            &mut self.contents.as_ref(),
            IDLOperation::Call,
            self.member,
            &args,
        )
        .expect("registered web-contents operation")
    }
}
